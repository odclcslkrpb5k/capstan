# shellcheck shell=bash
# The planted bugs that tools/plants.txt names. prove-checks runs each one in a copy of the tree.
# shellcheck disable=SC2329 # prove-checks calls each function by its name

time=crates/time/src/lib.rs
coded=crates/coded/src/lib.rs
main=crates/app/src/main.rs
args=crates/app/src/args.rs
confine=crates/confine/src/lib.rs
talk=crates/talk/src/lib.rs
helper=crates/keeper/src/helper.rs
filter=crates/confine/src/filter.rs

player=crates/app/src/player.rs
seek=crates/app/src/seek.rs
pace=crates/app/src/pace.rs
words=crates/app/src/words.rs
paint_turn=crates/paint/src/turn.rs
helper_main=crates/helper/src/main.rs
film=crates/helper/src/film.rs
part=crates/paint/src/part.rs
index=crates/helper/src/index.rs
wishes=crates/helper/src/wishes.rs
codec=crates/helper/src/codec.rs
sound=crates/helper/src/sound.rs
codecs_of_sound=crates/helper/src/voice.rs
voice=crates/sound/src/lib.rs
server=crates/sound/src/server.rs
store=crates/sound/src/store.rs
loud=crates/app/src/loud.rs
listener=crates/keeper/src/listener.rs
served=crates/keeper/src/served.rs
talk_texts=crates/talk/src/texts.rs
speller=crates/keeper/src/speller.rs
texts=crates/helper/src/texts.rs
subtitles=crates/app/src/subtitles.rs
about_app=crates/app/src/about.rs
about_helper=crates/helper/src/about.rs
about_keeper=crates/keeper/src/about.rs
talk_sound=crates/talk/src/sound.rs
paint_colour=crates/paint/src/colour.rs
paint_scale=crates/paint/src/scale.rs
paint_light=crates/paint/src/light.rs
chip=crates/helper/src/chip.rs
chip_hevc=crates/helper/src/chip/hevc.rs
coded_hevc=crates/coded/src/hevc.rs
keeper=crates/keeper/src/lib.rs
plant_unreviewed_tool() { sed -i -E 's/^(ARG PARANOID_TOOLS_REV=).*/\10000000000000000000000000000000000000000/' Dockerfile; }
plant_inexact_pin() { sed -i 's/^proptest = { version = "=/proptest = { version = "/' Cargo.toml; }
plant_uninherited_dependency() { sed -i 's/^proptest.workspace = true/proptest = "=1.12.0"/' crates/time/Cargo.toml; }
plant_short_git_commit() { sed -i 's|^proptest = .*|proptest = { git = "https://example.invalid/proptest", rev = "0123456" }|' Cargo.toml; }
plant_forgotten_crate() { sed -i '/^capstan-time$/d' tools/panic-crates.txt; }
plant_member_without_lints() { sed -i '/^\[lints\]/,$d' crates/app/Cargo.toml; }
plant_hidden_character() { printf '// \342\200\256\n' >> "$main"; }
plant_unexplained_constant() { sed -i '/^\/\/\/ Hours, minutes and seconds\. Days/d' "$time"; }
plant_secret() { printf '// %s%s\n' AKIA ABCDEFGHIJKLMNOP >> "$main"; }
# shellcheck disable=SC2016 # the variable is for the planted script
plant_unquoted_variable() { sed -i 's|^copy=.*|copy=$PWD/.cache/deny; ls $copy|' tools/deny; }
plant_script_not_executable() { chmod -x tools/deny; }
plant_stale_plant() { sed -i 's/use std::fmt;\$/use std::absent;$/' tools/plants.sh; }
plant_unformatted() { sed -i 's/^use std::fmt;$/use   std::fmt;/' "$time"; }
plant_unwrap() { sed -i 's/^    digits.parse().map_err(.*/    Ok(digits.parse().unwrap())/' "$time"; }
plant_unsafe_block() { printf '\npub fn planted() {\n    unsafe { std::hint::unreachable_unchecked() }\n}\n' >> "$time"; }
plant_unchecked_sum() { sed -i 's/seconds = sum.ok_or(Error::TooFar)?;/seconds = sum.ok_or(Error::TooFar)? + number;/' "$time"; }
plant_manifest_warning() { sed -i 's/^publish.workspace = true/&\nplanted = true/' crates/app/Cargo.toml; }
plant_refused_licence() { sed -i 's/^allow = \["MIT", /allow = [/' deny.toml; }
plant_dev_dependencies_unseen() { sed -i '/dev-dependencies\\\]/d' tools/deny; }
plant_debug_only() { printf '\n#[cfg(not(debug_assertions))]\ncompile_error!("planted: not in release");\n' >> "$time"; }
# In the release build alone, which is the one panic-sites reads: the tests would catch it first.
plant_new_panic() { sed -i 's/^    let missing = /    #[cfg(not(debug_assertions))]\n    let _ = digits.split_at(digits.len() \/ 2);\n&/' "$time"; }
plant_limit_off_by_one() { sed -i 's/number >= 60/number > 60/' "$time"; }
plant_sign_accepted() { sed -i 's/^    if digits.is_empty() || .*/    if digits.is_empty() {/' "$time"; }
plant_fraction_misplaced() { sed -i 's/FRACTION_DIGITS.saturating_sub(digits.len())/FRACTION_DIGITS.saturating_sub(digits.len().max(2))/' "$time"; }
plant_second_time_wins() { sed -i 's/if at.replace(time).is_some() {/if at.replace(time).is_some_and(|own| own != time) {/' "$args"; }
plant_endless_loop() { sed -i 's/^        let mut seconds = 0_u64;/        while std::hint::black_box(!text.is_empty()) {\n            std::hint::spin_loop();\n        }\n&/' "$time"; }
plant_wrong_status() { sed -i 's/ExitCode::FAILURE/ExitCode::from(3)/' "$main"; }
plant_lost_test() { sed -i 'N;/^#\[test\]\nfn every_error_says_what_is_wrong/,/^}/d;P;D' crates/time/tests/offset.rs; }
plant_reads_any_file() { sed -i '/SYS_pread64/s/\.flatten()\.collect/.flatten().take(0).collect/' "$filter"; }
plant_calls_allowed() { sed -i 's/program(list, Action::KillProcess, Action::Allow)/program(list, Action::Allow, Action::Allow)/' "$filter"; }
plant_a_call_too_many() { sed -i 's/^    libc::SYS_restart_syscall,$/    libc::SYS_openat,/' "$filter"; }
plant_runs_new_processes() { sed -i 's/has(0, THREAD)/has(0, THREAD.min(0))/' "$filter"; }
plant_any_device_asked() { sed -i 's/^            Rule::new(vec!\[is(0, Is::Eq, device)?, request\])$/            Rule::new(vec![is(0, Is::Ge, bits(0))?, request])/' "$filter"; }
plant_device_asked_anything() { sed -i 's/^const REQUEST: u64 = 0xFFFF;$/const REQUEST: u64 = 0xFF00;/' "$filter"; }
plant_device_run_as_a_program() { sed -i 's/^        mapped.push(Rule::new(vec!\[lacks(2, libc::PROT_EXEC)?, /        mapped.push(Rule::new(vec![lacks(2, libc::PROT_NONE)?, /' "$filter"; }
plant_half_locked_in() { sed -i 's/return Ok(false);/return Ok(threads == 0);/' "$confine"; }
plant_endless_buffer() { sed -i 's/limit(Resource::Fsize, limits.buffer,/limit(Resource::Fsize, limits.memory,/' "$confine"; }
plant_glibc_unsettled() { sed -i 's/^    settle_glibc()?;$/    let _ = settle_glibc;/' "$confine"; }
plant_another_thread_left() { sed -i 's/count() == 1 {/count() >= 1 {/' "$confine"; }
plant_waits_for_a_pipe() { sed -i 's/OFlags::RDONLY | OFlags::NONBLOCK | /OFlags::RDONLY | /' "$confine"; }
plant_buffer_out_of_bounds() { sed -i 's/(number < BUFFERS).then_some/(number <= BUFFERS).then_some/' "$talk"; }
plant_rest_not_looked_at() { sed -i 's/iter().all(|byte| \*byte == 0)/iter().take(1).all(|byte| *byte == 0)/' "$talk"; }
plant_picture_for_no_time() { sed -i 's/if until <= from {/if until < from {/' "$talk"; }
plant_unlocked_believed() { sed -i 's/is_locked_in(child.id()).unwrap_or(false)/is_locked_in(child.id()).is_ok()/' "$helper"; }
plant_wrong_buffer_believed() { sed -i 's/if (buffer, size) != (wish.buffer, wish.size) {/if size != wish.size {/' "$helper"; }
plant_hang_unnoticed() { sed -i 's/if busy \&\& left.is_zero() {/if !busy \&\& left.is_zero() {/' "$helper"; }
plant_wish_forgotten() { sed -i 's/unsent: again.is_some(),/unsent: false,/' "$helper"; }
plant_helper_left_running() { sed -i 's/drop(child.kill());/drop(child.try_wait());/' "$helper"; }
plant_picture_before() { sed -i 's/let nanos = over.div_ceil(\(.*\));$/let nanos = over.checked_div(\1).unwrap_or(0);/' "$film"; }
plant_stretch_kept_too_long() { sed -i 's/^        first <= wanted \&\& !is_led$/        first.max(wanted) < usize::MAX || !is_led/' "$film"; }
plant_near_says_wanted() { sed -i 's/^        let sample = self.sample(number).ok_or(/        let sample = self.sample(number.max(wanted)).ok_or(/' "$film"; }
plant_any_codec() { sed -i 's/^            _ => None,$/            _ => name.is_ascii().then_some(Self::Av1),/' "$codec"; }
plant_wide_colours_as_narrow() { sed -i 's/9 | 10 => (2627, 593)/9 | 10 => (2125, 722)/' "$paint_colour"; }
plant_darker_wraps() { sed -i 's/own.wrapping_shr(POINT).clamp(0, 255)/own.wrapping_shr(POINT) \& 255/' "$paint_colour"; }
plant_colours_shifted() { sed -i 's/Some(true) => part(middle.saturating_sub(whole \/ 2)),/Some(true) => part(middle).saturating_sub(whole \/ 2).max(0),/' "$paint_scale"; }
plant_lines_flicker() { sed -i 's/from.checked_div(to).and_then(NonZeroUsize::new)/from.checked_div(to).and(NonZeroUsize::new(1))/' "$paint_scale"; }
plant_panic_not_contained() { sed -i 's/panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(Reason::Damaged))/panic::catch_unwind(AssertUnwindSafe(|| ())).map_or(Err(Reason::Damaged), |()| work())/' "$helper_main"; }
plant_offset_forgotten() { sed -i 's/seeker: Seeker::new(at),/seeker: Seeker::new(Offset::from_nanos(at.nanos().min(1))),/' "$player"; }
plant_window_of_any_size() { sed -i 's/^                self.film = Some(turned(ours(size), self.turn));/                self.film = Some(turned(ours(size), self.turn)).filter(|own| own.w() < 0);/' "$player"; }
plant_room_ignored() { sed -i 's/^        let size = self.room.map_or(film, |room| self.fitted(film, room));/        let size = self.room.map_or(film, |_| film);/' "$player"; }
plant_failure_unsaid() { sed -i 's/^        drop(writeln!(io::stderr(), "capstan: {what}"));$/        drop(writeln!(io::sink(), "capstan: {what}"));/' "$player"; }
plant_name_in_disguise() { sed -i 's/shown.extend(sign.escape_debug());/shown.extend(sign.to_lowercase());/' "$words"; }
plant_gpu_unasked() { sed -i -e 's/^        Decode::Gpu => When::AtOnce,$/        Decode::Gpu | Decode::Auto => When::AtOnce,/' -e '/^        Decode::Auto => When::Slow,$/d' "$player"; }
plant_hidden_picture_shown() { sed -i 's/(self.shown.0..=latest).contains(shown)/(i64::MIN..=latest).contains(shown)/' "$film"; }
plant_turned_the_other_way() { sed -i 's/match self.quarters \& 3 {/match 4_u8.wrapping_sub(self.quarters) \& 3 {/' "$paint_turn"; }
plant_pixels_taken_for_square() { sed -i 's/saturating_mul(u64::from(pixel.0));/saturating_mul(u64::from(pixel.1));/' "$film"; }
plant_drag_starved() { sed -i 's/Some(Asked { which: Which::Near, .. }) => return None,/Some(Asked { at, which: Which::Near, .. }) if at == self.at => return None,/' "$seek"; }
plant_exact_never_comes() { sed -i 's/self.is_done = which != Which::Near || self.is_shown();/self.is_done = which == Which::Near || self.is_shown();/' "$seek"; }
plant_step_flickers() { sed -i 's/self.go(if is_forward { shown.until } else { before }, Way::Step);/self.go(if is_forward { shown.until } else { before }, Way::Jump);/' "$seek"; }
plant_past_the_end() { sed -i 's/own.nanos().saturating_sub(1));/own.nanos().saturating_add(1));/' "$seek"; }
plant_keys_swapped() { sed -i "s/Key::Char(',') => Message::Step(false),/Key::Char(',') => Message::Step(true),/; s/Key::Char('[.]') => Message::Step(true),/Key::Char('.') => Message::Step(false),/" "$player"; }
plant_others_forgotten() { sed -i 's/own.run.let_go_by(rest.min(next.max(others \/ 2)),/own.run.let_go_by(rest.min(next.min(1)),/' "$film"; }
plant_near_is_later() { sed -i 's/let Some(latest) = self.sample(wanted).map(|own| own.shown) else/let Some(latest) = self.sample(wanted).map(|_own| i64::MAX) else/' "$film"; }
plant_against_the_drag() { sed -i 's/if self.is_back { from > own.from } else { from < own.from };/if self.is_back { from < own.from } else { from > own.from };/' "$seek"; }
plant_late_answer_taken() { sed -i 's/self.asked.take_if(|own| own.number == number)/self.asked.take_if(|own| own.number >= number)/' "$seek"; }
plant_same_size_starts_over() { sed -i 's/match self.asked.filter(|own| own.view == view) {/match self.asked.filter(|own| own.view != view) {/' "$seek"; }
plant_controls_stay() { sed -i 's/^const REST: Duration = Duration::from_secs(2);/const REST: Duration = Duration::from_secs(2000);/' "$player"; }
plant_quick_row_differs() { sed -i 's/\*pair = \[\*one, between(\*one, \*next, WHOLE \/ 2)\];/*pair = [*one, between(*one, *next, WHOLE \/ 4)];/' crates/paint/src/scale.rs; }
plant_same_believed_of_none() { sed -i 's/Answer::Same { .. } if wish.shown.is_none() => return/Answer::Same { .. } if wish.number == 0 => return/' crates/keeper/src/helper.rs; }
plant_same_made_again() { sed -i 's/filter(|own| \*own == from)) {/filter(|own| *own == until)) {/' "$film"; }
plant_lost_picture_counts() { sed -i 's/(self.shown, self.is_done) = (None, false);/(self.shown, self.is_done) = (self.shown, false);/' "$seek"; }
plant_idle_time_wasted() { sed -i 's/^const MOST_TURNS: u32 = 128;/const MOST_TURNS: u32 = 0;/' "$helper_main"; }
plant_every_wish_stops_the_work() { sed -i 's/!(self.since..self.open).contains(&wish.at)/!(self.open..self.open).contains(\&wish.at)/' "$wishes"; }
plant_farther_one_offered() { sed -i 's/wish.at >= halfway(from, \*own));/wish.at >= halfway(*own, *own));/' "$film"; }
plant_fingers_as_fast_as_a_wheel() { sed -i 's/^const BY_FINGERS: i64 = 1_000_000_000 \/ 180;$/const BY_FINGERS: i64 = 5_000_000_000 \/ 120;/' "$player"; }
plant_shift_not_slower() { sed -i 's/^const SLOWER: i64 = 10;$/const SLOWER: i64 = 1;/' "$player"; }
plant_wheel_not_heard() { sed -i 's/^                let at = self.seeker.at().nanos().saturating_add_signed(far);$/                let at = self.seeker.at().nanos().saturating_add_signed(far.min(0));/' "$player"; }
plant_colours_of_tapes_left_apart() { sed -i 's/^    if own.info.sampling != paranoid_dv/    if own.info.sampling == paranoid_dv/' crates/helper/src/alone.rs; }
plant_wide_tapes_as_narrow() { sed -i 's/^        (480, true) => (40, 33),$/        (480, true) => (30, 33),/' crates/helper/src/alone.rs; }
plant_all_colours_as_half() { sed -i 's/^                    halved: (!info.is_full, false),$/                    halved: (true, false),/' crates/helper/src/alone.rs; }
plant_only_the_next_looked_at() { sed -i 's/ \&\& own.run.len() <= wanted.saturating_add(FAR) {$/ \&\& own.run.len() <= wanted.saturating_add(1) {/' crates/helper/src/order.rs; }
plant_vp8_in_the_newer_colours() { sed -i 's/^pub(crate) const BT601: u8 = 6;$/pub(crate) const BT601: u8 = 1;/' "$codec"; }
plant_vp9_unknown() { sed -i 's/^            b"vp09" | b"vp90" => Some(Self::Vp9),$/            b"vp90" => Some(Self::Vp9),/' "$codec"; }
plant_strip_waits_for_the_end() { sed -i 's/^            slot.is_drag = wish.is_some_and(|own| own.which == Which::Near);$/            slot.is_drag = wish.is_some();/' "$wishes"; }
plant_turned_the_wrong_way() { sed -i 's/^        self.turn = self.turn.turned(is_back);$/        self.turn = self.turn.turned(!is_back);/' "$player"; }
plant_other_turn_is_the_same() { sed -i 's/^            Some(Asked { at, .. }) if at == self.at => return None,$/&\n            _ if self.is_done \&\& self.view.map(|own| own.size) == Some(view.size) => return None,/' "$seek"; }
plant_drag_back_unseen() { sed -i 's/own.aim.is_back } else { at < own.from };/own.aim.is_back } else { at > own.from };/' "$wishes"; }
plant_next_stretch_left_out() { sed -i 's/firsts.iter().take(2).any(/firsts.iter().take(1).any(/' "$film"; }
plant_first_digit_lost() { sed -i "s/^        text.extend(digit);/        text.extend(digit.filter(char::is_ascii_punctuation));/" "$player"; }
plant_glimpse_of_any_size() { sed -i 's/<= LONGEST_GLIMPSE).then_some/<= LONGEST_SIDE).then_some/' "$talk"; }
plant_film_ends_over_a_glimpse() { sed -i 's/self.no_glimpses |= !unsent;/self.no_glimpses |= unsent;/' "$helper"; }
plant_still_colours_swapped() { sed -i 's/\[own\[2\], own\[1\], own\[0\], u8::MAX\]/[own[0], own[1], own[2], u8::MAX]/' "$player"; }
plant_work_ahead_starved() { sed -i 's/^const LOOK: usize = 512;/const LOOK: usize = 128;/' "$film"; }
plant_near_frames_go_first() { sed -i 's/u64::MAX.saturating_sub(sample.shown.abs_diff(self.at))/sample.shown.abs_diff(self.at)/' "$film"; }
plant_plays_too_fast() { sed -i 's/not_before: Some(Time::from_nanos(due))/not_before: Some(Time::from_nanos(due.min(1)))/' "$player"; }
plant_late_ones_not_left_out() { sed -i 's/^        (until.max(at), if is_behind/        (until.max(at.min(until)), if is_behind/' "$pace"; }
plant_open_group_entered_late() { sed -i 's/^        let is_led = shown(wanted) < shown(first);$/        let is_led = shown(wanted) < shown(first).min(None);/' "$film"; }
plant_frames_counted_twice() { sed -i 's/count.set(count.get().saturating_add(1));/count.set(count.get().saturating_add(4));/' "$film"; }
plant_settings_not_looked_at() { sed -i 's/^        own.new_run()?;$/        drop(own.new_run());/' "$film"; }
plant_bytes_averaged_otherwise() { sed -i 's/^            averages::<u8>(&Flat { samples, width }, (width, height), block, threads)$/            averages::<u8>(\&Flat { samples, width }, (width, height), (block.1, block.0), threads)/' "$paint_scale"; }
plant_option_always_on() { sed -i 's/^h264 = \["dep:paranoid-h264", .*$/default = ["h264"]\n&/' crates/helper/Cargo.toml; }
plant_sound_goes_on_from_elsewhere() { sed -i 's/^        if self.at != Some(from) {$/        if self.at.is_none() {/' "$sound"; }
plant_sound_without_what_leads_to_it() { sed -i 's/^        self.next = own.saturating_sub(.*;$/        self.next = own.max(lead.packets);/' "$sound"; }
plant_sound_time_multiplied() { sed -i 's/^    scaled(place, (second.0, 1), (second.1, rate.get()))$/    scaled(place, second, (1, rate.get()))/' "$sound"; }
plant_sound_too_loud_by_its_channels() { sed -i 's/^        let most = left.max(right).max(1.0);$/        let most = left.max(right).min(1.0);/' "$sound"; }
plant_sound_not_made_harmless() { sed -i 's/ own.clamp(-1.0, 1.0) / own /' "$listener"; }
plant_sound_believed_unlocked() { sed -i 's/^        if !helper.is_locked_in() {$/        if helper.is_locked_in() \&\& self.its.is_some() {/' "$served"; }
plant_sound_of_any_number() { sed -i 's/^                    Ok(Told::Block { number: own, is_partial }) if own == number => is_partial,$/                    Ok(Told::Block { number: own, is_partial }) if own >= number => is_partial,/' "$listener"; }
plant_sound_at_any_rate() { sed -i 's/^        RATES.contains(&rate).then_some(Self(rate))$/        (rate >= *RATES.start()).then_some(Self(rate))/' "$talk_sound"; }
plant_dependency_without_a_reason() { sed -i '/^| .seccompiler. |/d' docs/dependencies.md; }
plant_film_ahead_of_its_sound() { sed -i 's/^            self.sound = Sound::Awaited;$/            self.sound = Sound::Unheard;/' "$pace"; }
plant_film_over_before_its_sound() { sed -i 's/^        self.sound != Sound::Heard ||/        self.sound != Sound::Awaited ||/' "$pace"; }
plant_sound_of_an_earlier_run() { sed -i 's/^        if number != self.run.number || self.sound().is_none() {$/        if number > self.run.number || self.sound().is_none() {/' "$pace"; }
plant_sound_goes_on_in_pauses() { sed -i 's/^        (self.has_sound() && self.runs() && /        (self.has_sound() \&\& /' "$pace"; }
plant_cookie_too_short() { sed -i 's/^const COOKIE: usize = 256;$/const COOKIE: usize = 255;/' "$server"; }
plant_server_waited_for() { sed -i 's/^        thread::park_timeout(left);$/        thread::park();/' "$server"; }
plant_device_not_counted() { sed -i 's/checked_sub(held.saturating_mul(1000))?;$/checked_sub(held.min(1))?;/' "$server"; }
plant_unheard_said_once_for_all() { sed -i 's/^        if !self.is_unheard {$/        if !self.is_unheard \&\& self.run.number < 2 {/' "$voice"; }
plant_sound_joins_behind() { sed -i 's/^        if self.is_unheard \&\& !self.has_skipped \&\& behind > BEHIND {$/        if self.has_skipped \&\& behind > BEHIND {/' "$voice"; }
plant_silent_film_begins_early() { sed -i 's/^            self.line.seen = now();$/            self.line.seen = now().saturating_sub(self.line.seen.min(NANOS));/' "$voice"; }
plant_half_a_moment_of_sound() { sed -i 's/^        Poll::Ready(count.saturating_mul(MOMENT))$/        Poll::Ready(count.saturating_mul(SAMPLE))/' "$store"; }
plant_sound_left_out_not_counted() { sed -i 's/^        (heard >= self.after).then(.*$/        (heard >= self.after).then_some(heard)/' "$store"; }
plant_aac_always_on() { sed -i 's/^aac = \["dep:paranoid-aac"\]$/default = ["aac"]\n&/' crates/helper/Cargo.toml; }
plant_aac_begins_too_late() { sed -i 's/^const LEAD: usize = 12;$/const LEAD: usize = 1;/' "$codecs_of_sound"; }
plant_rate_as_the_file_says() { sed -i 's/Halves::new(rate.unwrap_or(said))/Halves::new(rate.map_or(said, |_| said))/' "$sound"; }
plant_two_programmes_as_one() { sed -i 's/^            return Self((0..places.len()).map(own).collect());$/            return Self((0..1).map(own).collect());/' "$sound"; }
plant_sides_swapped() { sed -i 's/^\( \{16\}let places: Vec<_> = frame.places.iter()\)\(.map(|own| of_aac(\*own)).collect();\)$/\1.rev()\2/' "$codecs_of_sound"; }
plant_too_little_in_hand() { sed -i 's/^pub(crate) const BUFFER: Duration = Duration::from_millis(400);$/pub(crate) const BUFFER: Duration = Duration::from_millis(100);/' "$server"; }
plant_mute_forgotten() { sed -i 's/^        self.is_muted = !self.is_muted;$/        self.is_muted = true;/' "$loud"; }
plant_volume_not_heard() { sed -i 's/^            voice.set_share(self.volume.share());$/            voice.set_share(self.volume.share().max(1.0));/' "$player"; }
plant_volume_jumps() { sed -i 's/^const RAMP: f32 = 480.0;$/const RAMP: f32 = 1.0;/' "$store"; }
plant_q_does_nothing() { sed -i "s/^        Key::Char('q') => Message::Quit,$/        Key::Char('Q') => Message::Quit,/" "$player"; }
plant_loud_cut_off() { sed -i 's|^            let most = (peak \* loud).max(1.0).recip();$|            let most = (peak * loud).mul_add(0.0, 1.0).recip();|' "$store"; }
plant_value_not_shown() { sed -i 's/^            value: level.map(|own| format!("{own:.*>3}%")).unwrap_or_default(),$/            value: level.map(|_| String::new()).unwrap_or_default(),/' "$loud"; }
plant_silence_unexplained() { sed -i 's/^            Hearing::None(why) => Some(format!("Sound: {}", words::why(why))),$/            Hearing::None(why) => Some(words::why(why).repeat(0)),/' "$loud"; }
plant_opus_begins_too_late() { sed -i 's/^const LEAD_OF_OPUS: u32 = 24_000;$/const LEAD_OF_OPUS: u32 = 3_840;/' "$codecs_of_sound"; }
plant_mp3_begins_too_late() { sed -i 's/^            Self::Mpeg(_) => paranoid_mpa::Decoder::LEAD_THREE,$/            Self::Mpeg(_) => 0,/' "$codecs_of_sound"; }
plant_slider_does_nothing() { sed -i 's/^                self.volume.set(to);$/                self.volume.set(to.max(100));/' "$player"; }
plant_always_opened_paused() { sed -i 's/^        pace.set_on(is_on);$/        pace.set_on(is_on \&\& at > Offset::from_nanos(u64::MAX - 1));/' "$player"; }
plant_first_sound_missing() { sed -i 's/^            self.begin(line.film, line.seen);$/            self.begin(Offset::from_nanos(line.film.nanos().saturating_add(40_000_000)), line.seen);/' "$pace"; }
plant_split_frames_lost() { sed -i 's/^    } else if film.is_packed() {$/    } else if film.is_packed() \&\& own >= film.count(track) {/' "$sound"; }
plant_last_picture_by_file_order() { sed -i 's/^            let before = self.beside(number, true).and_then(|own| self.sample(own));$/            let before = number.checked_sub(1).and_then(|own| self.sample(own));/' "$film"; }
plant_packets_not_taken_apart() { sed -i 's/^    if !index.is_packed() {$/    if !index.is_packed() || there > 0 {/' "$index"; }
plant_mpeg1_colours_aside() { sed -i 's/^    let across = across.map(|place| place != Place::Middle);$/    let across = across.map(|place| place != Place::Middle || size.0 > 0);/' crates/paint/src/lib.rs; }
plant_wheel_does_nothing() { sed -i 's/^const NOTCH: i64 = 5;$/const NOTCH: i64 = 0;/' "$player"; }
plant_loudspeaker_never_crossed_out() { sed -i 's/^        let is_silent = level.is_none() || volume.is_muted || volume.hundredths == 0;$/        let is_silent = level.is_none() \&\& volume.is_muted \&\& volume.hundredths == 0;/' "$loud"; }
plant_window_from_elsewhere() { sed -i 's/^            self.stretches.clear();$/            self.stretches.truncate(64);/' "$film"; }
plant_window_never_left() { sed -i 's/^            let is_elsewhere = shown == Shown::Nothing || is_far(film, track, time);$/            let is_elsewhere = shown == Shown::Nothing \&\& is_far(film, track, time);/' "$index"; }
plant_window_begins_with_its_sound() { sed -i 's/^const BEFORE: i64 = 1;$/const BEFORE: i64 = 0;/' "$sound"; }
plant_hevc_settings_not_read() { sed -i 's/^                match track.setup(\*b"hvcC") {$/                match track.setup(*b"hvcC").map(|own| own.get(..23).unwrap_or(own)) {/' "$codec"; }
plant_fields_not_told_apart() { sed -i 's/^        let is_later = |number: usize| number % 2 == later;$/        let is_later = |number: usize| number % 2 == later.max(7);/' "$paint_scale"; }
plant_fields_the_wrong_way_round() { sed -i 's/^    match (is_progressive, top_first) {$/    match (is_progressive, !top_first) {/' "$codec"; }
plant_thin_lines_lost() { sed -i 's/^            let slack = .*;$/            let slack = c.wrapping_sub(d).min(0);/' "$paint_scale"; }
plant_track_not_told() { sed -i 's/^        told.extend(wanted.as_deref());$/        told.extend(wanted.as_deref().filter(|own| own.is_empty()));/' "$served"; }
plant_track_for_all_ignored() { sed -i 's/position(|own| own\.1)/position(|own| own.0 == 0)/' "$sound"; }
plant_key_for_tracks_does_nothing() { sed -i "s/^        Key::Char('a') => Message::NextTrack,$/        Key::Char('a') => Message::Late,/" "$player"; }
plant_matroska_read_whole() { sed -i 's/^        (0..self.head.film().tracks().len()).any(|track| self.head.near(track, 0).is_some())$/        self.head.film().is_packed()/' "$index"; }
plant_delay_of_sound_rounded() { sed -i 's/^        place(shown, self.second, self.rate).saturating_add(self.late)$/        place(shown, self.second, self.rate).saturating_add(self.late.min(0))/' "$sound"; }
plant_helper_not_installed() { sed -i '/^place 755 .*capstan-helper/s/755/644/' tools/install; }
plant_pair_before_removed() { sed -i '/^remove_pairs_but /s/ [^ ]*$//' tools/install; }
plant_bounds_not_looked_at() { sed -i 's/^        let is_right = |own: &i32| bounds.contains(own);$/        let is_right = |own: \&i32| bounds.start() <= own;/' "$coded"; }
plant_blocks_behind_the_end() { sed -i 's/is_some_and(|end| end <= coded)/is_some_and(|end| end < !coded)/' "$coded"; }
plant_field_that_is_gone() { sed -i 's/^        if !is_there || among.is_field/        if !is_there \&\& among.is_field/' "$coded"; }
plant_early_key_for_tracks_is_lost() { sed -i 's/self.early = self.early.saturating_add(by);/self.early = self.early.min(by);/' "$player"; }
plant_i_does_nothing() { sed -i "s/^        Key::Char('i') => Message::About,$/        Key::Char('I') => Message::About,/" "$player"; }
plant_about_not_locked_in() { sed -i 's/^    if !helper.is_locked_in() {$/    if !helper.is_locked_in() \&\& patience.is_zero() {/' "$about_keeper"; }
plant_about_longer_than_its_room() { sed -i 's/^                if usize::try_from(bytes).map_or(true, |own| own > LONGEST_ABOUT) {$/                if usize::try_from(bytes).map_or(true, |own| own > 2 * LONGEST_ABOUT) {/' "$talk_sound"; }
plant_text_of_a_film_not_made_harmless() { sed -i 's/own.row(&words::harmless(name), &words::harmless(value));$/own.row(\&words::harmless(name), value);/' "$about_app"; }
plant_row_of_a_film_makes_rows() { sed -i "s/if matches!(own, '\\\\t' | '\\\\n' | '\\\\r') {/if matches!(own, '\\\\n' | '\\\\r') {/" "$about_helper"; }
plant_south_is_north() { sed -i 's/^    let north = if latitude < 0.0 /    let north = if latitude < -90.0 /' "$about_helper"; }
plant_vorbis_without_the_one_before() { sed -i 's/^            Self::Vorbis(_) => LEAD_OF_VORBIS,$/            Self::Vorbis(_) => LEAD_OF_VORBIS - 1,/' "$codecs_of_sound"; sed -i 's/^        self.next = own.saturating_sub(lead.packets.saturating_add(1));$/        self.next = own.saturating_sub(lead.packets);/' "$sound"; }
plant_samples_of_24_bits_too_soft() { sed -i 's/^    let up = 32_u32.checked_sub(depth)/    let up = 31_u32.checked_sub(depth)/' "$codecs_of_sound"; }
plant_which_byte_is_first_not_read() { sed -i 's/^                let setup = track.setup(\*b"pcmC").or_else(|| track.setup(\*b"enda"));$/                let setup = track.setup(*b"pcmC").filter(|own| own.is_empty());/' "$codecs_of_sound"; }
plant_copy_is_of_nothing() { sed -i 's/^    if own == Key::Char(.c.) \&\& is_with_ctrl {$/    if own == Key::Char('"'C'"') \&\& is_with_ctrl {/' "$player"; }
plant_lightest_and_mean_swapped() { sed -i 's/^        if let Some(most) = own.most {$/        if let Some(most) = own.mean {/' "$about_helper"; }
plant_menu_copies_the_other() { sed -i 's/item(MenuItem::new("Copy all", copy(true)))/item(MenuItem::new("Copy all", copy(false)))/' "$about_app"; }
plant_texts_without_room_unsaid() { sed -i 's/^            return (all, until.min(own.from));$/            return (all, until);/' "$talk_texts"; }
plant_same_texts_for_ever() { sed -i 's/if number != asked || until <= at {$/if number != asked || until < at {/' "$speller"; }
plant_older_text_missed() { sed -i 's/^const BEFORE: u64 = 10 \* SECOND;$/const BEFORE: u64 = SECOND \/ 10;/' "$texts"; }
plant_text_past_its_end() { sed -i 's/ \&\& self.at < own.until);$/ \&\& self.at <= own.until);/' "$subtitles"; }
plant_subtitles_of_another_film() { sed -i 's/^            \&\& rest.is_some_and(|own| own.first() == Some(\&b.\..))$/            \&\& rest.is_some_and(|own| !own.is_empty())/' "$subtitles"; }
plant_subtitles_stay_behind() { sed -i 's/^                self.subtitles.see(at);$/                self.subtitles.see(at.min(Offset::default()));/' "$player"; }
plant_average_rounded_wrong() { sed -i 's/factor: (1_u64 << Self::POINT).div_ceil(count) }$/factor: (1_u64 << Self::POINT).div_euclid(count) }/' "$paint_scale"; }
plant_subtitles_one_off() { sed -i 's/^        own.and_then(|own| u64::try_from(own).ok()).unwrap_or(0)$/        own.and_then(|own| u64::try_from(own).ok()).map_or(0, |own| own.saturating_sub(1))/' "$subtitles"; }
plant_subtitles_named_alike() { sed -i 's/^            Some(own) if count(all.len()) == 1 => own.clone(),$/            Some(own) if count(all.len()) >= 1 => own.clone(),/' "$words"; }
plant_languages_of_none() { sed -i 's/^    shared.write_all_at(&texts.listed(), 0)?;$/    texts.listed();/' "$helper_main"; }
plant_chip_believed() { sed -i 's/^            if !D::is_same(&ours, &made) {$/            if D::is_same(\&made, \&ours) \&\& !D::is_same(\&ours, \&made) {/' "$chip"; }
plant_steps_of_colours_twice() { sed -i 's/^    let colour_steps = \[blue.checked_sub(steps.0)?,/    let colour_steps = [blue,/' "$chip_hevc"; }
plant_made_of_what_never_was() { sed -i 's/^        self.run.is_sound(sample)$/        self.run.is_sound(sample) || sample > 0/' "$chip"; }
plant_gone_before_its_last_use() { sed -i 's/^        (\*sample, all.clone())$/        (*sample, all.iter().copied().filter(|own| own < sample).collect())/' "$chip"; }
plant_more_lie_than_are_told() { sed -i 's/^        while self.0.len() > most {$/        while self.0.len() > most.saturating_add(1) {/' "$chip"; }
plant_tiles_that_leave_out() { sed -i 's/ != Some(all) {$/ > Some(all) {/' "$coded_hevc"; }
plant_only_held_and_used() { sed -i 's/is_some_and(|own| own.is_used)/is_some_and(|own| own.is_used || !own.is_long)/' "$coded_hevc"; }
plant_chip_asked_again() { sed -i 's/^                    \*self.lent.borrow_mut() = Lent::None;$/                    drop(self.lent.borrow_mut());/' "$chip"; }
plant_chip_lent_again() { sed -i 's/^                self.no_chip = true;$/                self.no_chip = false;/' "$keeper"; }
plant_chip_gone_unsaid() { sed -i 's/^            if !is_told \&\& playing.is_alone() {$/            if !is_told \&\& !playing.is_alone() {/' "$helper_main"; }
plant_truehd_begins_too_late() { sed -i 's/^            Self::TrueHd(_) => paranoid_truehd::LEAD,$/            Self::TrueHd(_) => 1,/' "$codecs_of_sound"; }
plant_one_hitch_is_slow() { sed -i 's/^const IN_A_ROW: u32 = 2;$/const IN_A_ROW: u32 = 1;/' crates/helper/src/slow.rs; }
plant_driver_never_waits() { sed -i 's/^        self.when == When::Slow \&\& !self.is_started()$/        self.when == When::AtOnce \&\& !self.is_started()/' crates/keeper/src/chip.rs; }
plant_slow_unsaid() { sed -i 's/^            if held.is_some()$/            if held.is_none()/' "$helper_main"; }
plant_counted_as_stored() { sed -i 's/^        let order = (own.is_counted \&\& codec.is_out_of_order())/        let order = (own.is_edited \&\& codec.is_out_of_order())/' "$film"; }
plant_counted_led_pictures() { sed -i 's/^            while self.order.is_some() \&\& first > 0/            while self.order.is_none() \&\& first > 0/' "$film"; }
plant_sides_mixed() { sed -i 's/^            let left = (own.0 + back.0, own.1 - back.1);$/            let left = (own.0 + back.0, own.1 + back.1);/' crates/graph/src/spectrum.rs; }
plant_quiet_half_only() { sed -i 's/^            own = before.and(own);$/            own = before;/' crates/graph/src/levels.rs; }
plant_gaps_pass_for_whole() { sed -i 's/^                is_whole = false;$/                is_whole = true;/' crates/helper/src/drawn.rs; }
plant_held_sound_misplaced() { sed -i 's/^        \*first = begins.min(\*first);$/        *first = begins;/' crates/helper/src/drawn.rs; }
plant_wave_end_unsaid() { sed -i 's/^                if drawn.known() > told \&\& (!is_more || said/                if drawn.known() > told \&\& (is_more \&\& said/' "$helper_main"; }
plant_more_without_end() { sed -i 's/^                if self.pictured.take().is_some() {$/                if self.pictured.is_some() {/' crates/keeper/src/helper.rs; }
plant_more_of_any_film() { sed -i 's/Some(Answer::Film { drawn_of: Some(_), .. }))/Some(Answer::Film { .. }))/' crates/keeper/src/helper.rs; }
plant_sound_in_no_shape() { sed -i 's/^        if self.drawn_of.is_some() { room }/        if self.drawn_of.is_some() { film }/' "$player"; }
plant_never_made_again() { sed -i 's/^                if is_there(own) \&\& !again.contains(\&own) {$/                if is_there(own) \&\& !again.contains(\&wanted) {/' crates/helper/src/chip.rs; }
plant_scales_without_numbers() { sed -i 's/^            ui.set_labels(own.surface, labels.collect())?;$/            ui.set_labels(own.surface, labels.take(0).collect())?;/' "$player"; }
plant_vc1_as_stored() { sed -i 's/^            Self::Vc1(run) => run.place(sample),$/            Self::Vc1(run) => run.place(sample).map(|_| sample),/' "$codec"; }
plant_far_and_by_our_decoder() { sed -i 's/^        needs.is_some_and(|own| own.pixels >= FAR)$/        needs.is_some_and(|own| own.pixels >= FAR * 100)/' "$film"; }
plant_tones_in_octaves_only() { sed -i 's/^        let part = if self.is_even {$/        let part = if self.is_even \&\& tone < 0.0 {/' crates/graph/src/layout.rs; }
plant_columns_of_other_scales() { sed -i 's/^        if self.size != size || self.scales != scales {$/        if self.size != size {/' crates/helper/src/drawn.rs; }
plant_scales_not_chosen() { sed -i 's/^            self.scales = scales;$/            self.scales = other(scales);/' "$player"; }
plant_first_packet_believed() { sed -i 's/^            None if own == 0 \&\& wanders.is_some() => self.early(shown, \&heard),$/            None if own == 0 \&\& wanders.is_none() => self.early(shown, \&heard),/' "$sound"; }
plant_partial_unsaid() { sed -i 's/^        self.is_partial |= is_partial;$/        self.is_partial \&= is_partial;/' crates/keeper/src/listener.rs; }
plant_partial_said_again() { sed -i 's/^                        if is_partial \&\& !std::mem::replace(\&mut is_told, true) {$/                        if is_partial \&\& !std::mem::replace(\&mut is_told, false) {/' crates/sound/src/lib.rs; }
plant_earlier_frames_forgotten() { sed -i 's/^            Some(own) => i64::try_from(own).unwrap_or(0),$/            Some(own) => i64::try_from(own).unwrap_or(0).signum(),/' "$sound"; }
plant_begins_anywhere() { sed -i 's/^            is_there \&\& self.voice.begins(\&bytes)$/            is_there || self.voice.begins(\&bytes)/' "$sound"; }
plant_short_sound_coarse() { sed -i 's/^        let together = count.div_ceil(FINE).*$/        let together = count.div_ceil(FINE).max(MOST).next_power_of_two().min(MOST);/' crates/graph/src/levels.rs; }
plant_wave_in_pieces() { sed -i 's/^        let from = |own: u32| own.checked_sub(1).map_or(0, |own| ends(own).saturating_sub(1));$/        let from = |own: u32| own.checked_sub(1).map_or(0, |own| begins(own.saturating_add(1)));/' crates/helper/src/drawn.rs; }
plant_loudness_hides_the_wave() { sed -i 's/^        let is_loud = self.end >= LOUD/        let is_loud = self.end <= LOUD/' crates/helper/src/drawn.rs; }
plant_end_of_windows_lost() { sed -i 's/^            all.append(\&mut share.mix_all(frame.samples)?);$/            all.append(\&mut share.mix_all(frame.samples)?.drain(..0).collect());/' "$codecs_of_sound"; }
plant_gap_in_a_voice_ignored() { sed -i 's/^            paranoid_wma::VOICE => None,$/            paranoid_wma::VOICE => Some(480),/' "$codecs_of_sound"; }
plant_voice_of_phones_unprepared() { sed -i 's/^            Self::Amr(_) => LEAD_OF_AMR,$/            Self::Amr(_) => LEAD_OF_AMR \/ 9,/' "$codecs_of_sound"; }
plant_newer_helper_unused() { sed -i 's/^    if is_newer \&\& newer.is_file() { newer }/    if is_newer \&\& newer.is_dir() { newer }/' "$player"; }
plant_newer_helper_not_installed() { sed -i 's/^  more+=(".newer")$/  :/' tools/install; }
plant_old_helper_installed() { sed -i 's/ -ot \(.*capstan-helper \]\]\)/ -ef \1/' tools/install; }
plant_rows_of_two_kinds() { sed -i 's/^    (0..height).all(|number| kind(rows.row(number)) == (is_narrow, width))$/    (0..height).all(|number| kind(rows.row(number)).1 == width || !is_narrow)/' crates/paint/src/lib.rs; }
plant_drag_begins_the_next() { sed -i 's/^        let begun = if wish.which == Which::Near { 0 } else { self.begun };$/        let begun = if wish.which == Which::Near { self.begun } else { 0 };/' "$film"; }
plant_chip_picture_not_cut() { sed -i 's/^            let at = at.saturating_add(self.left).saturating_add(place)/            let at = at.saturating_add(place)/' "$chip"; }
plant_hlg_without_its_power() { sed -i 's/own.powf(0.2)/own.powf(0.0)/' "$paint_light"; }
plant_highlights_cut_off() { sed -i 's/^    if e < knee {/    if e < 1.0 {/' "$paint_light"; }
plant_colours_no_screen_has() { sed -i 's/^        place(light).max(from).min(until)/        place(light).wrapping_abs().min(until)/' "$paint_light"; }
plant_brightest_not_looked_at() { sed -i 's/^            brightest: self.colour.brightest,/            brightest: own.brightest,/' "$film"; }
plant_range_only_the_file_says() { sed -i 's/^            transfer: either(own.transfer, self.colour.transfer),/            transfer: either(own.transfer, own.transfer),/' "$film"; }
plant_least_late_not_looked_for() { sed -i 's/^        late.min_by_key(|own| own.0).map_or/        late.min_by_key(|own| own.1).map_or/' "$film"; }
plant_left_out_counts_as_quick() { sed -i 's/ last.is_some_and(|own| own.1 < times.0);/ last.is_some_and(|own| own.1 > times.0);/' crates/helper/src/slow.rs; }
plant_same_while_it_plays() { sed -i 's/^        if wish.which == Which::Soon {$/        if wish.which == Which::Soon \&\& wish.shown.is_none() {/' "$wishes"; }
plant_wanted_where_it_was() { sed -i 's/^                self.at = from;$/                self.at = at;/' "$seek"; }
plant_never_behind() { sed -i 's/^        if at > until {$/        if at > until \&\& self.behind.is_some() {/' "$pace"; }
plant_part_not_seen() { sed -i 's/^        let part = own.crop.map(/        let part = own.crop.filter(|own| own.x == 0).map(/' "$film"; }
plant_part_between_colours() { sed -i 's/from(part.x, part.width, steps.0);$/from(part.x, part.width, steps.0.min(1));/' "$part"; }
plant_part_mixed_by_its_height() { sed -i 's/colour::known(picture.colour.matrix, picture.light.height)/colour::known(picture.colour.matrix, height)/' "$part"; }
plant_room_by_what_is_seen() { sed -i 's/^        u64::from(self.stored.0).saturating_mul/        u64::from(self.size.width()).saturating_mul/' "$film"; }
plant_halves_not_seen() { sed -i 's/^        self.two_times = is_of_two.then_some(number);/        self.two_times = is_of_two.then_some(usize::MAX);/' "$film"; }
plant_later_half_as_the_earlier() { sed -i 's/^    if look.is_later {$/    if look.is_later \&\& own.depth > 12 {/' crates/helper/src/main.rs; }
plant_halves_where_it_is_behind() { sed -i 's/^            wish.which != Which::Soon \&\& made/            wish.which != Which::Near \&\& made/' "$film"; }
plant_colours_of_the_file_first() { sed -i 's/ either(of_codec, track.colour) {$/ either(track.colour, of_codec) {/' crates/helper/src/about.rs; }
plant_colours_of_the_codec_alone() { sed -i 's/^        if \*own == NOT_SAID {$/        if *own == NOT_SAID \&\& file == 0 {/' crates/helper/src/about.rs; }
plant_emphasis_kept() { sed -i 's/^    if own.is_emphasized {$/    if own.is_emphasized \&\& own.rate < 48_000 {/' crates/helper/src/voice.rs; }
plant_emphasis_begins_anew() { sed -i 's/^        self.0 = Some((before, last));$/        self.0 = Some((last, before));/' crates/helper/src/emphasis.rs; }
plant_emphasis_of_another_curve() { sed -i 's/pole: 0.6268, zero: 0.1897 /pole: 0.6303, zero: 0.1390 /' crates/helper/src/emphasis.rs; }
plant_theora_not_known() { sed -i 's/^            b"theo" => Some(Self::Theora),$/            b"thea" => Some(Self::Theora),/' "$codec"; }
plant_theora_beside_its_colours() { sed -i 's/(own.width < light.width, own.height < light.height)/(own.width > light.width, own.height > light.height)/' "$codec"; }
plant_dts_express_not_known() { sed -i 's/b"dtsc" | b"dtse" | b"dtsh" | b"dtsl" => {/b"dtsc" | b"dtsf" | b"dtsh" | b"dtsl" => {/' crates/helper/src/voice.rs; }
plant_tta_not_known() { sed -i 's/^            b"TTA1" => Some/            b"TTA2" => Some/' crates/helper/src/voice.rs; }
plant_wavpack_of_matroska_not_told_apart() { sed -i 's/if bytes.starts_with(b"wvpk") {/if bytes.len() > 1 {/' crates/helper/src/voice.rs; }
plant_monkey_passed_not_counted() { sed -i 's/^                passed = end;/                passed = 0;/' crates/helper/src/voice.rs; }
plant_monkey_last_frame_too_long() { sed -i 's/|own| own.saturating_sub(shown))/|own| own.saturating_add(shown).saturating_add(1))/' crates/helper/src/sound.rs; }
plant_monkey_wanted_frame_passed() { sed -i 's/self.place(own) <= self.wanted())/self.place(own) >= self.wanted())/' crates/helper/src/sound.rs; }
plant_speex_not_made_ready() { sed -i 's/^const LEAD_OF_SPEEX: usize = 50;/const LEAD_OF_SPEEX: usize = 10;/' crates/helper/src/voice.rs; }
plant_drawing_in_a_colour_that_is_not_there() { sed -i 's/usize::from(\*dot) < own.colours.len())/usize::from(*dot) <= own.colours.len())/' crates/talk/src/drawings.rs; }
plant_drawing_of_the_one_before() { sed -i 's/is_some_and(|own| own <= at));/is_some_and(|own| own < at));/' crates/helper/src/texts.rs; }
plant_drawing_without_what_came_before() { sed -i 's/load(\*own, &mut bytes) && decoder.begins(&bytes));/load(*own, \&mut bytes) \&\& !bytes.is_empty());/' crates/helper/src/texts.rs; }
plant_drawing_not_turned_with_the_film() { sed -i 's/Rect::new(below(\*place), place.x(), place.h(), place.w()),/Rect::new(below(*place), place.y(), place.h(), place.w()),/' crates/app/src/overlays.rs; }
plant_drawing_squeezed_into_a_cut_film() { sed -i 's/    if !is_square || wide <= 0/    if is_square || wide <= 0/' crates/app/src/overlays.rs; }
plant_subtitles_key_lost_at_first() { sed -i 's/            self.early = self.early.saturating_add(1);/            self.early = self.early.saturating_sub(1);/' crates/app/src/subtitles.rs; }
plant_flash_taken_for_a_telephone() { sed -i 's/paranoid_mpeg4::Run::flash(limits)/paranoid_mpeg4::Run::new(limits)/' crates/helper/src/codec.rs; }
plant_flash_voice_not_known() { sed -i 's/Decoder::plain(paranoid_speex::Band::Wide, false)/Decoder::plain(paranoid_speex::Band::Narrow, false)/' crates/helper/src/voice.rs; }
plant_musepack_seven_not_made_ready() { sed -i 's/^const LEAD_OF_SEVEN: usize = 32;/const LEAD_OF_SEVEN: usize = 1;/' crates/helper/src/voice.rs; }
plant_long_packet_not_heard() { sed -i 's/^const LONG_PACKET: u32 = 32 << 20;/const LONG_PACKET: u32 = 2 << 20;/' crates/helper/src/sound.rs; }
plant_too_loud_comes_out_on_the_other_side() { sed -i 's/i32::MAX.wrapping_shr(up))/i32::MAX.wrapping_shr(up.min(1)))/' crates/helper/src/voice.rs; }
plant_halves_later_than_they_belong() { sed -i 's/early.saturating_add(self.halves.late())/early.saturating_sub(self.halves.late())/' crates/helper/src/sound.rs; }
plant_halves_end_too_early() { sed -i 's/self.halves.go(all, is_last)/self.halves.go(all, is_last \&\& early < 0)/' crates/helper/src/sound.rs; }
plant_halves_let_all_tones_through() { sed -i 's/^const SOFT: f64 = 8.0;/const SOFT: f64 = 1.0;/' crates/helper/src/halves.rs; }
plant_packed_disc_taken_for_plain() { sed -i 's/if track.codec == \*b"DST "/if track.codec == *b"DST_"/' crates/helper/src/voice.rs; }
plant_two_helpers_at_once() { sed -i 's/^            drop(before.map(JoinHandle::join));/            drop(before);/' crates/keeper/src/lib.rs; }
plant_stops_after_one_file() { sed -i 's/^            return is_over;/            return is_over \&\& self.place > 9;/' crates/app/src/player.rs; }
plant_stops_at_what_is_no_film() { sed -i 's/^const SKIP: Duration = Duration::from_secs(3);/const SKIP: Duration = Duration::from_secs(300);/' crates/app/src/player.rs; }
plant_buffer_lost_with_its_film() { sed -i 's/^        own.free.extend(self.asked.take().into_iter()/        own.free.extend(None.into_iter()/' crates/app/src/player.rs; }
plant_real_video_not_known() { sed -i 's/^            b"rv10" | b"rv20" =>/            b"rv10" | b"rv21" =>/' crates/helper/src/codec.rs; }
plant_track_that_has_nothing() { sed -i 's/^    let full = || known().filter(|own| film.count(own.0) > 0);/    let full = || known().filter(|own| film.count(own.0) == 0);/' crates/helper/src/film.rs; }
plant_window_waits_for_a_picture() { sed -i 's/^                self.window(program)?;$/                drop(program.windows());/' crates/app/src/player.rs; }
plant_later_real_not_known() { sed -i 's/^            b"rv30" | b"rv40" =>/            b"rv30" | b"rv41" =>/' crates/helper/src/codec.rs; }
plant_real_not_known() { sed -i 's/^            b"cook" | b"28_8" | b"14_4" /            b"cook" | b"28_8" | b"14.4" /' crates/helper/src/voice.rs; }
plant_real_second_not_made_ready() { sed -i 's/^const LEAD_OF_SPEECH: u32 = 150 \* 160;/const LEAD_OF_SPEECH: u32 = 5 * 160;/' crates/helper/src/voice.rs; }
plant_too_many_plants_in_a_part() { sed -i 's/^        part: .*/        part: [0, 1]/' .github/workflows/*.yml; }
plant_list_longer_than_its_room() { sed -i 's/is_ok_and(|own| own <= LONGEST_LIST)/is_ok_and(|own| own <= 2 * LONGEST_LIST)/' "$talk_sound"; }
plant_list_of_the_files_beside_the_player() { sed -i 's/^                all.extend(own.into_iter().map(|own| folder.join(own)));$/                all.extend(own.into_iter().filter(|_| folder.is_dir()));/' crates/app/src/player.rs; }
plant_address_of_a_file_not_read() { sed -i 's/^        \&\& begin.eq_ignore_ascii_case(ADDRESS)$/        \&\& begin == ADDRESS/' crates/helper/src/list.rs; }
plant_other_answer_for_a_list() { sed -i 's/^        Told::List { bytes } if what == LIST => bytes,$/        Told::List { bytes } if !what.is_empty() => bytes,/' "$about_keeper"; }
plant_silence_between_two_files() { sed -i 's/^        self.store.put(block.get(..count).unwrap_or(&block));$/        self.store.put(block.get(count..).unwrap_or(\&block));/' crates/sound/src/deck.rs; }
plant_next_file_only_once() { sed -i 's/^            own @ (After::Nothing | After::Ready(_)) => own,$/            After::Nothing | After::Ready(_) => After::Nothing,/' crates/sound/src/deck.rs; }
plant_sound_goes_on_at_another_speed() { sed -i 's/^                    (is_like \&\& is_alone).then_some/                    (is_like || is_alone).then_some/' crates/sound/src/deck.rs; }
plant_next_film_whatever_is_wanted() { sed -i 's/filter(|own| own.number == number)?;$/filter(|own| own.number >= number)?;/' "$pace"; }
plant_sound_waits_for_no_picture() { sed -i 's/^        let is_alone = !tracks.iter().any(|own| own.kind == Kind::Picture);$/        let is_alone = !tracks.is_empty();/' crates/helper/src/sound.rs; }
plant_all_shown_as_forced() { sed -i 's/own.parts.retain(|own| own.is_forced);$/own.parts.retain(|own| own.is_forced || !own.dots.is_empty());/' crates/app/src/subtitles.rs; }
plant_forced_file_not_known() { sed -i 's/^        let small = name.to_lowercase();$/        let small = name.clone();/' crates/app/src/subtitles.rs; }
plant_forced_not_offered() { sed -i 's/^        let forced = self.has_forced.then_some(Chosen::Forced);$/        let forced = self.names.is_empty().then_some(Chosen::Forced);/' crates/app/src/subtitles.rs; }
plant_forced_flag_lost() { sed -i 's/^        is_forced: flags & 2 != 0,$/        is_forced: flags \& 4 != 0,/' crates/talk/src/texts.rs; }
plant_notices_out_of_date() { sed -i 's/^| bitflags | .*/| bitflags | 1.0.0 | MIT |/' THIRD-PARTY-NOTICES.md; }
plant_damaged_release_installed() { sed -i 's/ || die "the download is damaged. Nothing was changed"$/ || true/' install.sh; }
plant_release_without_newer_helper() { sed -i 's/^cp -p ".built\/newer\/capstan-helper-v3" .*/true/' tools/pack; }
plant_forced_track_not_told() { sed -i 's/^            is_forced: own.is_forced,$/            is_forced: own.is_forced \&\& own.is_default,/' crates/helper/src/texts.rs; }
plant_xhe_begun_anywhere() { sed -i 's/^            Self::Aac(own) => own.begins(packet),$/            Self::Aac(own) => own.begins(packet) || !packet.is_empty(),/' crates/helper/src/voice.rs; }
plant_xhe_not_far_enough() { sed -i 's/^const BACK_OF_AAC: usize = 4096;$/const BACK_OF_AAC: usize = 64;/' crates/helper/src/voice.rs; }
plant_far_beginning_not_counted() { sed -i 's/^        self.behind = self.next.saturating_sub(begins);$/        self.behind = begins.saturating_sub(self.next);/' crates/helper/src/sound.rs; }
plant_atrac_set_up_by_others() { sed -i 's/^    const OWN: usize = 18;$/    const OWN: usize = 16;/' crates/helper/src/voice.rs; }
plant_atrac3plus_not_known() { sed -i 's/ | b"at3p" | b"atrc" => atrac/ | b"atrc" => atrac/' crates/helper/src/voice.rs; }
plant_sonys_last_of_four_is_low() { sed -i 's/^    const FOUR: u32 = 0x107;$/    const FOUR: u32 = 0x00F;/' crates/helper/src/voice.rs; }
plant_qdesign_not_known() { sed -i 's/^            b"QDMC" | b"QDM2" => {$/            b"QDMC" => {/' crates/helper/src/voice.rs; }
plant_first_qdesign_not_known() { sed -i 's/^                let own = paranoid_qdm::Decoder::new(track.codec, track/                let own = paranoid_qdm::Decoder::new(*b"QDM2", track/' crates/helper/src/voice.rs; }
plant_late_taken_for_silence() { sed -i 's/^        if !sound.is_late() {$/        if !sound.is_late() || from > 0 {/' crates/helper/src/drawn.rs; }
plant_stream_places_not_kept() { sed -i 's/^        self.apart = info.rate.into();$/        self.apart = u64::MAX;/' crates/helper/src/stream.rs; }
plant_stream_ended_for_good() { sed -i 's/^            (self.time, self.has_ended) = (\*time, false);$/            (self.time, self.has_ended) = (*time, self.has_ended);/' crates/helper/src/stream.rs; }
plant_vp6_of_avi_upside_down() { sed -i 's/^        let shape = Shape { from_below: form == Form::Turned, part };$/        let shape = Shape { from_below: form == Form::Flash, part };/' crates/helper/src/vp6.rs; }
plant_vp6_not_cut() { sed -i 's/^        if let Some(part) = part.filter(|_| self.run.is_empty()) {$/        if let Some(part) = part.filter(|_| self.run.len() > 1) {/' crates/helper/src/vp6.rs; }
plant_stream_without_end_to_a_question() { sed -i 's/^            if spent >= MOST {$/            if spent >= MOST.saturating_mul(1000) {/' crates/helper/src/stream.rs; }
plant_pair_without_its_languages() { sed -i 's/^            track: Some(track),$/            track: (track == 0).then_some(track),/' crates/app/src/subtitles.rs; }
plant_pair_written_loud_not_found() { sed -i 's/lies_in.to_uppercase()/lies_in.to_lowercase()/' crates/helper/src/main.rs; }
plant_times_of_any_length() { sed -i 's/^        if length > LONGEST_TIMES {$/        if length > LONGEST_TIMES.saturating_mul(2) {/' crates/helper/src/main.rs; }
plant_fields_told_as_whole_pictures() { sed -i 's/^        if let Some(own) = own.is_interlaced {$/        if let Some(own) = own.is_interlaced.map(|own| !own) {/' crates/helper/src/about.rs; }
plant_loudspeakers_that_are_not_there() { sed -i 's/unbounded_shr(\*bit) \& 1 == 1/unbounded_shr(*bit) \& 1 == 0/' crates/helper/src/about.rs; }
plant_jpegs_not_made_beside() { sed -i 's/^        let is_group = self.codec.is_made_beside() \&\& own.data.len() == 1;$/        let is_group = self.codec.is_made_beside() \&\& own.data.len() == 2;/' crates/helper/src/film.rs; }
plant_jpegs_on_more_threads_than_there_are() { sed -i 's/^        self.ahead = pictures.min(self.threads.get().saturating_sub(1));$/        self.ahead = pictures.min(self.threads.get());/' crates/helper/src/alone.rs; }
plant_red_taken_for_blue_in_jpegs() { sed -i 's/^        std::mem::swap(blue, red);$/        std::mem::swap(red, blue);\n        std::mem::swap(blue, red);/' crates/helper/src/studio.rs; }
plant_jpegs_wide_colours_not_doubled() { sed -i 's/^        if is_colour \&\& wide == 4 {/        if is_colour \&\& wide == 3 {/' crates/helper/src/alone.rs; }
plant_jpegs_of_one_time() { sed -i 's/^        fields(false, is_upper_first/        fields(true, is_upper_first/' crates/helper/src/alone.rs; }
plant_starts_of_old_films_believed() { sed -i 's/^            run.push(&\[\]).ok();$/            run.len();/' crates/helper/src/codec.rs; }
plant_palette_changes_late() { sed -i 's/^        let until = all.partition_point(|own| own.before <= number);$/        let until = all.partition_point(|own| own.before < number);/' crates/helper/src/film.rs; }
plant_first_change_of_a_palette_wins() { sed -i 's/^            if some == other \&\& !\*is_said {$/            if some == other {/' crates/helper/src/old.rs; }
plant_other_descriptions_not_gone_by() { sed -i 's/^        let is_other = form(number) != before;$/        let is_other = form(number) > before.max(1);/' crates/helper/src/film.rs; }
plant_red_taken_for_blue_in_old_films() { sed -i 's/^            colours: Some(\[plane(&self.blue), plane(&self.red)\]),$/            colours: Some([plane(\&self.red), plane(\&self.blue)]),/' crates/helper/src/old.rs; }
plant_samples_of_archives_too_bright() { sed -i 's/^            own.info.depth = MOST_BITS;$/            own.info.depth = MOST_BITS.saturating_sub(1);/' crates/helper/src/lossless.rs; }
plant_few_colours_spread_too_far() { sed -i 's/between(\*own, between(\*own, \*beside));$/between(*own, *beside);/' crates/helper/src/lossless.rs; }
plant_red_taken_for_blue_in_archives() { sed -i 's/^                    std::mem::swap(first, second);$/                    std::mem::swap(second, first);\n                    std::mem::swap(first, second);/' crates/helper/src/lossless.rs; }
plant_grey_archives_too_harsh() { sed -i 's/^            Colours::Grey => ((false, false), true),$/            Colours::Grey => ((false, false), false),/' crates/helper/src/lossless.rs; }
plant_range_of_archives_not_believed() { sed -i 's/^            is_full: track.colour.and_then(|own| own.is_full),$/            is_full: track.colour.and_then(|own| own.is_full).filter(|own| !own),/' crates/helper/src/lossless.rs; }
plant_empty_samples_of_archives_seen() { sed -i 's/^            let is_seen = !data.is_empty();$/            let is_seen = data.len() < usize::MAX;/' crates/helper/src/lossless.rs; }
plant_captures_not_made_beside() { sed -i 's/^        matches!(self, Self::Jpeg | Self::Huff)$/        matches!(self, Self::Jpeg)/' crates/helper/src/codec.rs; }
plant_size_of_screens_by_the_file() { sed -i 's/^        if self.is_sized_by_file \&\& !data.is_empty() {$/        if self.is_sized_by_file \&\& data.is_empty() {/' crates/helper/src/old.rs; }
plant_key_pictures_of_screens_not_told() { sed -i 's/^        self.run.push_told(data, self.is_key.take())$/        self.run.push_told(data, self.is_key.take().filter(|own| *own))/' crates/helper/src/old.rs; }
plant_end_of_a_heavy_picture_not_looked_for() { sed -i 's/^            if !self.index.read_on()? {$/            if self.index.is_long() || !self.index.read_on()? {/' crates/helper/src/film.rs; }
plant_parts_in_the_colours_of_the_first() { sed -i 's/let colours = own.palette.to_vec();$/let colours = event.objects().next()?.palette.to_vec();/' crates/helper/src/texts.rs; }
plant_vc1_settings_of_mp4_not_read() { sed -i 's/track.setup(\*b"priv").or_else(|| track.setup(\*b"dvc1"))/track.setup(*b"priv").or_else(|| track.setup(*b"dvcC"))/' crates/helper/src/codec.rs; }
plant_encrypted_sound_not_known() { sed -i 's/^        b"enca" | b"encv" | b"drms" | b"drmi" => /        b"encv" | b"drmi" => /' crates/helper/src/about.rs; }
plant_headers_of_mpeg_in_packets_not_read() { sed -i '/^fn mpeg(/,/^}/s/track.setup(\*b"priv")/track.setup(*b"none")/' crates/helper/src/codec.rs; }
plant_headers_of_mpeg4_in_packets_not_read() { sed -i 's/track.setup(\*b"esds").or_else(|| track.setup(\*b"priv"))/track.setup(*b"esds").or_else(|| track.setup(*b"none"))/' crates/helper/src/codec.rs; }
plant_settings_of_wmv8_not_read() { sed -i '/^fn before_vc1(/,/^}/s/track.setup(\*b"priv")/track.setup(*b"none")/' crates/helper/src/codec.rs; }
plant_nothing_in_place_of_an_unknown_picture() { sed -i 's/^        let seen = self.in_its_place(&stretch, number);$/        let seen = self.in_its_place(\&stretch, number).max(number);/' crates/helper/src/film.rs; }
plant_beginnings_of_wmv8_by_the_file() { sed -i 's/^        if matches!(self, Self::BeforeVc1(_)) {$/        if matches!(self, Self::BeforeVc1(Version::First)) {/' crates/helper/src/codec.rs; }
plant_all_colours_of_dnxhr_as_half() { sed -i 's/^            paranoid_dnxhd::Chroma::Full => (false, false),$/            paranoid_dnxhd::Chroma::Full => (false, true),/' crates/helper/src/studio.rs; }
plant_later_lines_of_dnxhd_first() { sed -i 's/^        fields: fields(info.is_progressive, true),$/        fields: fields(info.is_progressive, false),/' crates/helper/src/studio.rs; }
plant_plain_colours_in_other_places() { sed -i 's/^        std::mem::swap(light, blue);$/        std::mem::swap(light, red);/' crates/helper/src/studio.rs; }
plant_dnxhd_as_wide_as_stored() { sed -i 's/own.width == width)?.pixel;/own.width != width)?.pixel;/' crates/helper/src/alone.rs; }
plant_all_threads_while_it_plays() { sed -i 's/^        if which == Which::Exact \&\& self.begun == 0 {/        if which == Which::Exact {/' crates/helper/src/film.rs; }
plant_gbr_of_dnxhr_as_light() { sed -i 's/^    let is_mistaken = info.kind == DNXHR_444 \&\& !info.is_rgb \&\& is_full;$/    let is_mistaken = info.kind == DNXHR_444 \&\& !info.is_rgb \&\& !is_full;/' crates/helper/src/studio.rs; }
plant_range_of_cineform_not_heeded() { sed -i 's/^        full: info.colour.is_full,$/        full: !info.colour.is_full,/' crates/helper/src/studio.rs; }
plant_second_of_cineform_as_the_first() { sed -i 's/^                let own = own.picture_in(data, is_second.into(), stop, \&mut room);$/                let own = own.picture_in(data, (!is_second).into(), stop, \&mut room);/' crates/helper/src/alone.rs; }
plant_lines_of_cineform_not_cut() { sed -i 's/^        let (wide, high) = (plane.width.min(wide), plane.height.min(size.1));$/        let (wide, high) = (plane.width.min(wide), plane.height.max(size.1));/' crates/helper/src/studio.rs; }
plant_memory_of_pictures_not_left_to_others() { sed -i 's/^        self.spare = spare.clone();$/        self.spare = Spare { room: spare.room.clone(), ..Spare::default() };/' crates/helper/src/alone.rs; }
plant_range_of_apv_not_heeded() { sed -i 's/^        full: if said == Colour::UNSAID { is_full } else { info.colour.is_full },$/        full: is_full,/' crates/helper/src/studio.rs; }
plant_colours_of_apv_as_light_and_two() { sed -i 's/^    let said = said!(info.colour);$/    let said = Colour { matrix: 1, ..said!(info.colour) };/' crates/helper/src/studio.rs; }
plant_kept_again_counts_twice() { sed -i 's/^        self.held = self.held.saturating_sub(before).saturating_add(pixels);$/        self.held = self.held.saturating_sub(before.min(1)).saturating_add(pixels);/' crates/helper/src/forward.rs; }
plant_fours_of_colours_as_twos() { sed -i 's/^        let halved = if self.place == Place::Fours { 4 } else { 2 };$/        let halved = if self.place == Place::Fours { 3 } else { 2 };/' crates/paint/src/lib.rs; }
plant_still_of_another_codec_not_passed_over() { sed -i 's/^        let wanted = self.of_its_kind(wanted);$/        let wanted = self.of_its_kind(wanted).min(wanted);/' crates/helper/src/film.rs; }
plant_sorenson_in_the_middle_numbers() { sed -i '/^const fn of_sorenson(/,/^}$/s/^        full: true,$/        full: false,/' crates/helper/src/codec.rs; }
plant_still_before_the_film() { sed -i 's/film.is_whole() \&\& film.count(at) == 1;/film.is_whole() \&\& film.count(at) == 0;/' crates/helper/src/film.rs; }
plant_indeo_with_all_numbers() { sed -i '/^const fn of_indeo(/,/^}$/s/full: false,/full: true,/' crates/helper/src/codec.rs; }
plant_intel_looked_for_too_near() { sed -i 's/^const BACK_OF_INTEL: usize = 512;$/const BACK_OF_INTEL: usize = 64;/' crates/helper/src/voice.rs; }
plant_indeo_audio_as_the_other() { sed -i 's/intel(track, paranoid_imc::Kind::Indeo)/intel(track, paranoid_imc::Kind::Music)/' crates/helper/src/voice.rs; }
plant_films_of_cameras_on_four_threads() { sed -i 's/matches!(self, Self::ProRes | Self::Dnx | Self::CineForm | Self::Apv)/matches!(self, Self::Dnx | Self::CineForm | Self::Apv)/' crates/helper/src/codec.rs; }
