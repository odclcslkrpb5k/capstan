//! The real program in a real window, on a virtual X server. It needs `capstan-helper` beside it,
//! which `cargo test --workspace` builds.

// A module of tests, so that clippy.toml's exemptions reach its helpers too.
#[cfg(test)]
mod window {
    use std::fs;
    use std::io::{BufRead as _, BufReader, Read as _};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{Receiver, channel};
    use std::thread::{self, sleep};
    use std::time::{Duration, Instant};

    use x11rb::connection::Connection as _;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConfigureWindowAux, ConnectionExt as _,
        CreateWindowAux, ImageFormat, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
        MOTION_NOTIFY_EVENT, MapState, WindowClass,
    };
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    /// Far longer than anything here takes, on a loaded machine too.
    const LONG: Duration = Duration::from_secs(20);

    /// Where the sound server is, if there is one, in the folder of a test.
    const SOCKET: &str = "sound";

    const GREYS: &str = include_str!("../../helper/films/greys.hex");
    const QUARTERS: &str = include_str!("../../helper/films/quarters.hex");

    fn bytes(film: &str) -> Vec<u8> {
        let digits: Vec<_> = film.chars().filter_map(|own| own.to_digit(16)).collect();
        let byte = |two: &[u32]| {
            two.iter().fold(0_u32, |sum, own| sum.wrapping_mul(16).wrapping_add(*own))
        };
        digits.chunks(2).map(|two| u8::try_from(byte(two)).unwrap()).collect()
    }

    fn wait_for<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(own) = ready() {
                return own;
            }
            assert!(start.elapsed() < LONG, "waited too long for {what}");
            sleep(Duration::from_millis(5));
        }
    }

    struct Screen {
        server: Child,
        player: Child,
        beside: Option<Child>,
        x: RustConnection,
        root: u32,
        folder: PathBuf,
    }

    impl Drop for Screen {
        fn drop(&mut self) {
            let all = [Some(&mut self.player), Some(&mut self.server), self.beside.as_mut()];
            for child in all.into_iter().flatten() {
                drop(child.kill());
                drop(child.wait());
            }
            drop(fs::remove_dir_all(&self.folder));
        }
    }

    impl Screen {
        fn new(name: &str, film: &[u8], more: &[&str]) -> Self {
            Self::of_size("800x600", name, film, more)
        }

        fn of_size(size: &str, name: &str, film: &[u8], more: &[&str]) -> Self {
            Self::with(size, name, film, more, |_| None)
        }

        /// With whatever else is to run beside the player, in the folder of the test. The film waits to be played.
        fn with(
            size: &str,
            name: &str,
            film: &[u8],
            more: &[&str],
            beside: impl FnOnce(&Path) -> Option<Child>,
        ) -> Self {
            Self::playing(size, name, film, &[&["--paused"], more].concat(), beside)
        }

        /// As a user opens it, unless `more` says otherwise.
        fn playing(
            size: &str,
            name: &str,
            film: &[u8],
            more: &[&str],
            beside: impl FnOnce(&Path) -> Option<Child>,
        ) -> Self {
            // Tests run beside each other, and some play the same film.
            static NUMBER: AtomicU32 = AtomicU32::new(0);
            let own = NUMBER.fetch_add(1, Ordering::Relaxed);
            let folder =
                std::env::temp_dir().join(format!("capstan-{}-{own}-{name}", std::process::id()));
            fs::create_dir(&folder).unwrap();
            let beside = beside(&folder);
            fs::write(folder.join(name), film).unwrap();
            let mut server = Command::new("Xvfb")
                .args([
                    "-displayfd",
                    "1",
                    "-screen",
                    "0",
                    &format!("{size}x24"),
                    "-nolisten",
                    "tcp",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut number = String::new();
            BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
            let display = format!(":{}", number.trim());
            let (x, screen) =
                wait_for("the server", || RustConnection::connect(Some(&display)).ok());
            let root = x.setup().roots[screen].root;
            let player = Command::new(env!("CARGO_BIN_EXE_capstan"))
                .arg(folder.join(name))
                .args(more)
                .current_dir(&folder)
                .env("DISPLAY", &display)
                .env("XDG_CACHE_HOME", &folder)
                .env("PULSE_SERVER", format!("unix:{}", folder.join(SOCKET).display()))
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            Self { server, player, beside, x, root, folder }
        }

        /// The player's window, once it can be seen, and its title.
        fn window(&self) -> (u32, String) {
            self.window_with("")
        }

        /// The first of its windows whose title has these words.
        fn window_with(&self, words: &str) -> (u32, String) {
            wait_for("a window", || {
                let children = self.x.query_tree(self.root).ok()?.reply().ok()?.children;
                children.into_iter().find_map(|own| {
                    let state = self.x.get_window_attributes(own).ok()?.reply().ok()?.map_state;
                    let text = |name: AtomEnum| {
                        let own = self.x.get_property(false, own, name, AtomEnum::ANY, 0, 200);
                        let own = own.ok()?.reply().ok()?.value;
                        Some(String::from_utf8_lossy(&own).into_owned())
                    };
                    let (title, class) = (text(AtomEnum::WM_NAME)?, text(AtomEnum::WM_CLASS)?);
                    (state == MapState::VIEWABLE
                        && class.contains("capstan")
                        && title.contains(words))
                    .then_some((own, title))
                })
            })
        }

        fn size(&self, window: u32) -> (u16, u16) {
            let own = self.x.get_geometry(window).unwrap().reply().unwrap();
            (own.width, own.height)
        }

        /// Blue, green and red. The film is in a window within this one, whose pixels are not this
        /// one's: so the whole screen is asked.
        fn pixel(&self, window: u32, x: u16, y: u16) -> [u8; 3] {
            let place = [x, y].map(|own| i16::try_from(own).unwrap());
            let at = self.x.translate_coordinates(window, self.root, place[0], place[1]);
            let at = at.unwrap().reply().unwrap();
            let format = ImageFormat::Z_PIXMAP;
            let image = self.x.get_image(format, self.root, at.dst_x, at.dst_y, 1, 1, !0);
            image.unwrap().reply().unwrap().data[..3].try_into().unwrap()
        }

        fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
            self.x.xtest_fake_input(kind, detail, 0, self.root, x, y, 0).unwrap();
            self.x.sync().unwrap();
        }

        /// How many windows are on the screen.
        fn windows(&self) -> usize {
            let all = self.x.query_tree(self.root).unwrap().reply().unwrap().children;
            // One may be gone by now.
            let state = |own: &u32| self.x.get_window_attributes(*own).unwrap().reply().ok();
            all.iter().filter_map(state).filter(|own| own.map_state == MapState::VIEWABLE).count()
        }

        /// Moves the pointer to a place in a window.
        fn point(&self, window: u32, x: u16, y: u16) {
            let place = [x, y].map(|own| i16::try_from(own).unwrap());
            let at = self.x.translate_coordinates(window, self.root, place[0], place[1]);
            let at = at.unwrap().reply().unwrap();
            self.fake(MOTION_NOTIFY_EVENT, 0, at.dst_x, at.dst_y);
        }

        /// Lets the controls go, as they do when the pointer rests over the window.
        fn rest(&self, window: u32) {
            self.point(window, 20, 20);
            self.point(window, 21, 20);
        }

        fn key(&self, keysym: u32) {
            let setup = self.x.setup();
            let (first, last) = (setup.min_keycode, setup.max_keycode);
            let map = self
                .x
                .get_keyboard_mapping(first, last.wrapping_sub(first).wrapping_add(1))
                .unwrap()
                .reply()
                .unwrap();
            let each = usize::from(map.keysyms_per_keycode);
            let at = map.keysyms.chunks(each).position(|row| row[0] == keysym).unwrap();
            let code = first.wrapping_add(u8::try_from(at).unwrap());
            self.fake(KEY_PRESS_EVENT, code, 0, 0);
            self.fake(KEY_RELEASE_EVENT, code, 0, 0);
        }

        /// Where the pointer is.
        fn click(&self, button: u8) {
            self.fake(BUTTON_PRESS_EVENT, button, 0, 0);
            self.fake(BUTTON_RELEASE_EVENT, button, 0, 0);
        }

        /// With Shift held around it: that on the left, as X's own keyboards have it.
        fn shifted(&self, act: impl FnOnce()) {
            self.held(50, act);
        }

        /// The same with Ctrl.
        fn with_ctrl(&self, act: impl FnOnce()) {
            self.held(37, act);
        }

        fn held(&self, key: u8, act: impl FnOnce()) {
            self.fake(KEY_PRESS_EVENT, key, 0, 0);
            act();
            self.fake(KEY_RELEASE_EVENT, key, 0, 0);
        }

        /// The text that another program would paste now, or none.
        fn clipboard(&self) -> String {
            let atom = |name: &[u8]| self.x.intern_atom(false, name).unwrap().reply().unwrap().atom;
            let [clipboard, text, to] = [&b"CLIPBOARD"[..], b"UTF8_STRING", b"PASTED"].map(atom);
            let own = self.x.generate_id().unwrap();
            let aux = CreateWindowAux::new();
            let class = WindowClass::INPUT_ONLY;
            self.x.create_window(0, own, self.root, 0, 0, 1, 1, 0, class, 0, &aux).unwrap();
            self.x.convert_selection(own, clipboard, text, to, x11rb::CURRENT_TIME).unwrap();
            self.x.flush().unwrap();
            let told =
                wait_for("what is on the clipboard", || match self.x.poll_for_event().unwrap() {
                    Some(Event::SelectionNotify(told)) => Some(told.property),
                    _ => None,
                });
            // The server's word for nobody having it.
            if told == x11rb::NONE {
                return String::new();
            }
            let value = self.x.get_property(true, own, to, AtomEnum::ANY, 0, 1 << 16).unwrap();
            String::from_utf8(value.reply().unwrap().value).unwrap()
        }

        fn see(&self, window: u32, (x, y): (u16, u16), wanted: [u8; 3]) {
            wait_for("the picture", || {
                let own = self.pixel(window, x, y);
                own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 12).then_some(())
            });
        }
    }

    #[test]
    fn it_shows_the_picture_of_the_time_that_is_asked_for() {
        let screen = Screen::new("greys.ivf", &bytes(GREYS), &["--at", "1.2513"]);
        let (window, title) = screen.window();
        assert_eq!(title, "greys.ivf");
        see_picture(&screen, window, 30);
    }

    #[test]
    fn the_window_is_as_large_as_the_film_and_has_its_colours() {
        let film = include_str!("../../helper/films/quarters-large.mp4.hex");
        let screen = Screen::of_size("2000x1500", "own.mp4", &bytes(film), &[]);
        let (window, _) = screen.window();
        assert_eq!(screen.size(window), (1600, 1200));
        screen.rest(window);
        see_quarters(&screen, window, (1600, 1200));
    }

    /// Red and green over blue and white, over all of a window.
    fn see_quarters(screen: &Screen, window: u32, (width, height): (u16, u16)) {
        let place = |own: u16, quarters: u16| (own / 4).saturating_mul(quarters);
        let (left, right) = (place(width, 1), place(width, 3));
        let (top, bottom) = (place(height, 1), place(height, 3));
        screen.see(window, (left, top), [0, 0, 255]);
        screen.see(window, (right, top), [0, 255, 0]);
        screen.see(window, (left, bottom), [255, 0, 0]);
        screen.see(window, (right, bottom), [255, 255, 255]);
        // Just within the edges, so that it is the whole picture and not a part.
        screen.see(window, (3, 3), [0, 0, 255]);
        let last = |own: u16| own.saturating_sub(4);
        screen.see(window, (last(width), last(height)), [255, 255, 255]);
    }

    /// X has the wheel as two buttons: up, and down.
    const WHEEL: (u8, u8) = (4, 5);

    /// A step over the picture is five seconds, so of this film of two and a half one leads to either end.
    #[test]
    fn a_wheel_over_the_picture_goes_through_the_film() {
        let screen = Screen::new("wheel.ivf", &bytes(GREYS), &["--paused"]);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        // Above the controls: a wheel over the slider for the volume is its own.
        screen.point(window, 200, 40);
        let (up, down) = WHEEL;
        screen.click(down);
        see_picture(&screen, window, 59);
        screen.click(up);
        see_picture(&screen, window, 0);
        // With Shift it is a tenth of that: half a second, less a bit that is rounded away.
        screen.shifted(|| screen.click(down));
        see_picture(&screen, window, 11);
    }

    /// Clockwise with r and back with R, in the window as it is: 1200 by 900 is what a picture on its side has room for.
    #[test]
    fn r_turns_the_film() {
        let film = include_str!("../../helper/films/quarters-large.mp4.hex");
        let screen = Screen::of_size("2000x1500", "turns.mp4", &bytes(film), &[]);
        let (window, _) = screen.window();
        screen.rest(window);
        see_quarters(&screen, window, (1600, 1200));
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        // It is 900 wide now, with 350 of nothing on both sides.
        let [red, green, blue, white] = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [255, 255, 255]];
        let see = |[first, second, third, fourth]: [[u8; 3]; 4]| {
            for (x, y, wanted) in
                [(575, 300, first), (1025, 300, second), (575, 900, third), (1025, 900, fourth)]
            {
                screen.see(window, (x, y), wanted);
            }
            screen.see(window, (300, 600), [0, 0, 0]);
        };
        screen.key(0x72);
        see([blue, red, white, green]);
        assert_eq!(screen.size(window), (1600, 1200));
        // Half round it is as large as at first, and only its places tell.
        screen.key(0x72);
        screen.see(window, (400, 300), white);
        screen.see(window, (1200, 900), red);
        for _ in 0..3 {
            screen.shifted(|| screen.key(0x72));
        }
        see([green, white, red, blue]);
        screen.key(0x72);
        see_quarters(&screen, window, (1600, 1200));
    }

    /// 1600 by 1200 on a screen of half that.
    #[test]
    fn a_film_larger_than_the_screen_opens_in_a_window_that_fits() {
        let film = include_str!("../../helper/films/quarters-large.mp4.hex");
        let screen = Screen::new("large.mp4", &bytes(film), &[]);
        let (window, _) = screen.window();
        let (width, height) = screen.size(window);
        assert!(width <= 800 && height <= 600 && width > 400, "{width} by {height}");
        assert!((width / 4 * 3).abs_diff(height) <= 3, "{width} by {height}");
        screen.rest(window);
        see_quarters(&screen, window, (width, height));
    }

    #[test]
    fn the_picture_follows_the_window() {
        let screen = Screen::new("follows.ivf", &bytes(QUARTERS), &[]);
        let (window, _) = screen.window();
        screen.rest(window);
        // More often than there are buffers.
        for (width, height) in
            [(400, 300), (320, 240), (600, 450), (480, 360), (360, 270), (560, 420)]
        {
            let size = ConfigureWindowAux::new().width(u32::from(width)).height(u32::from(height));
            screen.x.configure_window(window, &size).unwrap().check().unwrap();
            see_quarters(&screen, window, (width, height));
        }
    }

    /// Four minutes of a wave of 1000 Hz at 8000 samples a second, one channel of 8 bits, as a WAV.
    fn tone() -> Vec<u8> {
        const COUNT: u32 = 240 * 8000;
        let numbers = |own: &[u32]| own.iter().flat_map(|own| own.to_le_bytes()).collect();
        // Plain samples, one channel; and one byte for each.
        let form: Vec<u8> = numbers(&[16, 0x1_0001, 8000, 8000, 0x8_0001]);
        let (all, data): (Vec<u8>, Vec<u8>) = (numbers(&[COUNT + 36]), numbers(&[COUNT]));
        let mut own = [b"RIFF", &all[..], b"WAVEfmt ", &form, b"data", &data].concat();
        // Eight samples for each wave, half as high as there can be.
        own.extend([128, 173, 192, 173, 128, 83, 64, 83].iter().cycle().take(240 * 8000));
        own
    }

    /// It is as large as the window, whatever the shape of that; and while nothing plays, its wave grows to the end.
    #[test]
    fn a_file_of_sound_is_drawn_in_all_of_the_window() {
        let screen = Screen::new("tone.wav", &tone(), &["--paused"]);
        let (window, _) = screen.window();
        screen.rest(window);
        for (width, height) in [(600, 300), (360, 420), (560, 420)] {
            let size = ConfigureWindowAux::new().width(u32::from(width)).height(u32::from(height));
            screen.x.configure_window(window, &size).unwrap().check().unwrap();
            // The time is in the middle of the tones, which have four fifths of the width.
            wait_for("the time", || {
                let own = screen.pixel(window, width / 5 * 2, height / 2);
                own.starts_with(&[255, 255, 255]).then_some(())
            });
            // What is in the middle of the left side's wave at the end is loud.
            wait_for("the end of the wave", || {
                let own = screen.pixel(window, width - 3, height * 3 / 40);
                own.starts_with(&[235, 195, 130]).then_some(())
            });
            // Tones are named at the left, above the controls, where nothing is heard yet: letters are light, and no color.
            wait_for("a number", || {
                let near = (3..20).flat_map(|x| (height / 4..height / 2).map(move |y| (x, y)));
                let mut seen = near.map(|(x, y)| screen.pixel(window, x, y));
                seen.any(|own| own.iter().all(|own| *own > 150)).then_some(())
            });
        }
    }

    /// The tone of 1000 Hz of a file whose highest is 4000 is half way down the window, and with `l` farther down.
    #[test]
    fn l_draws_sound_by_the_other_scale() {
        let screen = Screen::new("scales.wav", &tone(), &["--paused", "--at", "60"]);
        let (window, _) = screen.window();
        screen.rest(window);
        let (width, height) = screen.size(window);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        // The tones begin at 32 hundredths of the height, and are 68 high: two of the 7.6 octaves down. That is above the controls, which come and go.
        let row = height / 2;
        let see = |is_there: bool| {
            wait_for(if is_there { "the tone" } else { "no tone" }, || {
                let mut own = (row - 5..=row + 5).map(|y| screen.pixel(window, width / 8, y));
                // What is as loud as this is yellow. By the other scale the wave's faint third harmonic is here, which is red.
                (own.any(|own| own[1] > 150 && own[2] > 180) == is_there).then_some(())
            });
        };
        for is_there in [true, false, true] {
            see(is_there);
            screen.key(0x6c);
        }
    }

    /// Which of the greys is in the middle of the window.
    fn picture(screen: &Screen, window: u32) -> u32 {
        let (width, height) = screen.size(window);
        let light = f64::from(screen.pixel(window, width / 2, height / 3)[0]) * 219.0 / 255.0;
        let number = (light + 16.0 - 20.0) / 3.0;
        (0..60)
            .min_by(|a, b| {
                (f64::from(*a) - number).abs().total_cmp(&(f64::from(*b) - number).abs())
            })
            .unwrap()
    }

    fn see_picture(screen: &Screen, window: u32, wanted: u32) {
        wait_for(&format!("picture {wanted}"), || {
            (picture(screen, window) == wanted).then_some(())
        });
    }

    #[test]
    fn keys_go_to_the_pictures_beside_and_to_both_ends() {
        let screen = Screen::new("keys.ivf", &bytes(GREYS), &["--at", "1.2513"]);
        let (window, _) = screen.window();
        see_picture(&screen, window, 30);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        let [comma, dot, home, end, left] = [0x2c, 0x2e, 0xff50, 0xff57, 0xff51];
        for (key, wanted) in [
            (dot, 31),
            (dot, 32),
            (comma, 31),
            (home, 0),
            (dot, 1),
            (end, 59),
            (comma, 58),
            (left, 0),
        ] {
            screen.key(key);
            see_picture(&screen, window, wanted);
        }
    }

    /// A digit begins it. What is no time stays to be mended, and Escape leaves the picture as it was.
    /// Pictures 30 to 59 follow each other, each a 24th of a second after the one before.
    #[test]
    fn a_film_plays_at_its_own_pace_and_stops() {
        let screen = Screen::new("plays.ivf", &bytes(GREYS), &["--at", "1.2513"]);
        let (window, _) = screen.window();
        see_picture(&screen, window, 30);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        let space = 0x20;
        let start = Instant::now();
        screen.key(space);
        let mut seen = vec![30];
        wait_for("the end", || {
            let own = picture(&screen, window);
            assert!(own >= *seen.last().unwrap(), "{own} after {seen:?}");
            if own != *seen.last().unwrap() {
                seen.push(own);
            }
            (own == 59).then_some(())
        });
        // 29 pictures of 41.7 ms. It takes longer on a machine that cannot keep up, but never less.
        assert!(start.elapsed() > Duration::from_millis(1190), "{:?}", start.elapsed());
        assert!(seen.len() > 10, "{seen:?}");
        // From the end it begins again.
        screen.key(space);
        wait_for("the beginning", || (3..30).contains(&picture(&screen, window)).then_some(()));
        screen.key(space);
        // What was on its way still comes: two at the most, at once.
        sleep(Duration::from_millis(150));
        let own = picture(&screen, window);
        sleep(Duration::from_millis(300));
        assert_eq!(picture(&screen, window), own);
    }

    /// A sound server with a device that nobody hears.
    fn sound_server(folder: &Path) -> Child {
        let socket = folder.join(SOCKET);
        let unix = format!("--load=module-native-protocol-unix socket={}", socket.display());
        let child = Command::new("pulseaudio")
            .args(["-n", "--daemonize=no", "--use-pid-file=no", "--exit-idle-time=-1"])
            .args(["--disable-shm=yes", "--log-level=error"])
            .arg(format!("{unix} auth-anonymous=1"))
            .arg("--load=module-null-sink sink_name=none format=float32le rate=48000 channels=2")
            .env("HOME", folder)
            .env("XDG_RUNTIME_DIR", folder)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait_for("the sound server", || socket.exists().then_some(()));
        child
    }

    /// Records what the device is given, and says when it first is as loud as this.
    fn when_loud(folder: &Path, least: f32) -> (Child, Receiver<Instant>) {
        let mut child = Command::new("parec")
            .args(["--device=none.monitor", "--format=float32le", "--rate=48000", "--channels=2"])
            // Not less, or a server on a busy machine does not keep up.
            .args(["--latency-msec=40", "--raw"])
            .env("PULSE_SERVER", format!("unix:{}", folder.join(SOCKET).display()))
            .env("HOME", folder)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut from = child.stdout.take().unwrap();
        let (say, heard) = channel();
        thread::spawn(move || {
            let mut bytes = [0; 4];
            while from.read_exact(&mut bytes).is_ok() {
                if f32::from_le_bytes(bytes).abs() > least {
                    return say.send(Instant::now()).unwrap_or(());
                }
            }
        });
        (child, heard)
    }

    /// The film has a tone from its first second on, and its 24th picture is there a thousandth after that.
    #[test]
    fn what_is_heard_goes_with_what_is_seen() {
        let film = bytes(include_str!("../../helper/films/ac3.mp4.hex"));
        let beside = |folder: &Path| Some(sound_server(folder));
        let screen = Screen::with("800x600", "sound.mp4", &film, &[], beside);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        let (mut recorder, loud) = when_loud(&screen.folder, 0.1);
        let space = 0x20;
        for from in ["the beginning", "the end"] {
            let begun = Instant::now();
            screen.key(space);
            let seen = wait_for("the 24th", || {
                (24..40).contains(&picture(&screen, window)).then(Instant::now)
            });
            if from == "the beginning" {
                let heard = loud.recv_timeout(LONG).unwrap();
                let off = seen.max(heard).duration_since(seen.min(heard));
                assert!(off < Duration::from_millis(120), "{off:?}");
            }
            assert!(begun.elapsed() > Duration::from_millis(1000));
            wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
            // It is heard to its end, and is over then.
            sleep(Duration::from_millis(400));
        }
        recorder.kill().unwrap();
        recorder.wait().unwrap();
    }

    /// The button plays, as the space bar does. While the film is muted all of its tone goes by unheard.
    #[test]
    fn a_film_is_played_by_its_button_and_can_be_muted() {
        let film = bytes(include_str!("../../helper/films/ac3.mp4.hex"));
        let beside = |folder: &Path| Some(sound_server(folder));
        let screen = Screen::with("800x600", "muted.mp4", &film, &[], beside);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        // Softer than any key but the one for silence makes it.
        let (mut recorder, loud) = when_loud(&screen.folder, 0.001);
        screen.key(u32::from('m'));
        let (_, height) = screen.size(window);
        // Over the shuttle, and first in its row.
        screen.point(window, 20, height - 62);
        screen.point(window, 21, height - 62);
        screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
        assert!(loud.try_recv().is_err());
        screen.key(u32::from('m'));
        // What the server has in hand is still silent, and then over.
        sleep(Duration::from_millis(600));
        screen.key(0x20);
        loud.recv_timeout(LONG).unwrap();
        recorder.kill().unwrap();
        recorder.wait().unwrap();
    }

    /// The track that is meant for all is silent; the next one is not.
    #[test]
    fn another_track_is_heard_after_a_key() {
        // The first is silent to its end, and the next is not. Each in a player of its own: nothing here waits for a picture that
        // passes, as a busy machine may never show it.
        for (keys, is_loud) in [("", false), ("a", true)] {
            let film = bytes(include_str!("../../helper/films/tracks.mp4.hex"));
            let beside = |folder: &Path| Some(sound_server(folder));
            let name = format!("tracks{keys}.mp4");
            let screen = Screen::with("800x600", &name, &film, &[], beside);
            let (window, _) = screen.window();
            see_picture(&screen, window, 0);
            screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
            let (mut recorder, loud) = when_loud(&screen.folder, 0.001);
            // While it plays.
            screen.key(0x20);
            for key in keys.chars() {
                screen.key(u32::from(key));
            }
            if is_loud {
                // On a busy machine the sound can begin so late that this short film is over before its tone. Then it is played again. If
                // the key were lost, it would never be loud.
                wait_for("the other track", || {
                    let own = loud.recv_timeout(Duration::from_millis(700)).ok();
                    if own.is_none() && picture(&screen, window) == 59 {
                        screen.key(0x20);
                    }
                    own
                });
                // The first key came before anybody knew which tracks there are, most likely. This one does not.
                screen.key(u32::from('a'));
            }
            wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
            // What was loud was heard by now.
            assert!(loud.try_recv().is_err());
            recorder.kill().unwrap();
            recorder.wait().unwrap();
        }
    }

    #[test]
    fn the_wheel_over_the_slider_makes_a_film_silent_and_loud() {
        let film = bytes(include_str!("../../helper/films/ac3.mp4.hex"));
        let beside = |folder: &Path| Some(sound_server(folder));
        let screen = Screen::with("800x600", "wheeled.mp4", &film, &[], beside);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        let (mut recorder, loud) = when_loud(&screen.folder, 0.001);
        let (_, height) = screen.size(window);
        let (up, down) = WHEEL;
        let turn = |button, count| (0..count).for_each(|_| screen.click(button));
        screen.point(window, 150, height - 62);
        // From 100 to nothing takes 20 notches of 5.
        turn(down, 20);
        screen.key(0x20);
        wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
        assert!(loud.try_recv().is_err());
        // The controls left as the film played and the pointer lay still. Without them, what is under it is the film.
        screen.point(window, 149, height - 62);
        turn(up, 10);
        // What the server has in hand is still silent, and then over.
        sleep(Duration::from_millis(600));
        screen.key(0x20);
        loud.recv_timeout(LONG).unwrap();
        recorder.kill().unwrap();
        recorder.wait().unwrap();
    }

    /// It opens beside a film that plays on, and the same key closes it.
    #[test]
    fn i_tells_what_is_known_of_the_film() {
        let film = bytes(include_str!("../../helper/films/notes.mp4.hex"));
        let screen = Screen::new("notes.mp4", &film, &[]);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        for _ in 0..2 {
            screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
            screen.key(0x69);
            let (about, title) = screen.window_with("About");
            assert_eq!(title, "About notes.mp4");
            screen.x.set_input_focus(InputFocus::PARENT, about, x11rb::CURRENT_TIME).unwrap();
            // The heading of the file is selected at first, and then its name.
            screen.with_ctrl(|| screen.key(0x63));
            let is_there = || screen.clipboard().starts_with("File\nName: notes.mp4\n");
            wait_for("all of the file", || is_there().then_some(()));
            screen.key(0xff54);
            screen.with_ctrl(|| screen.key(0x63));
            wait_for("the name alone", || (screen.clipboard() == "notes.mp4").then_some(()));
            // The key for a menu, and there the second of two.
            for key in [0xff67, 0xff54, 0xff54, 0xff0d] {
                screen.key(key);
            }
            wait_for("all, by the menu", || is_there().then_some(()));
            screen.key(0x69);
            wait_for("its end", || {
                let own = screen.x.get_window_attributes(about).unwrap().reply();
                own.map_or(true, |own| own.map_state != MapState::VIEWABLE).then_some(())
            });
        }
        see_picture(&screen, window, 0);
    }

    /// Whether there are letters of subtitles in the lower half of a window: nothing else has their colour.
    fn has_letters(screen: &Screen, window: u32) -> bool {
        /// Blue, green and red of them.
        const LETTERS: [u8; 3] = [0xF0, 0xF4, 0xF4];
        let (width, height) = screen.size(window);
        let (across, down) = (width, height / 2);
        let at = screen.x.translate_coordinates(window, screen.root, 0, down.cast_signed());
        let at = at.unwrap().reply().unwrap();
        let format = ImageFormat::Z_PIXMAP;
        let image =
            screen.x.get_image(format, screen.root, at.dst_x, at.dst_y, across, down, !0).unwrap();
        image.reply().unwrap().data.chunks(4).any(|own| own[..3] == LETTERS)
    }

    /// The film has texts from 0.5 seconds to 2.2, and the file beside it one from 2.3 on.
    #[test]
    fn subtitles_are_seen_with_their_pictures() {
        let film = bytes(include_str!("../../helper/films/texts.mp4.hex"));
        let beside = |folder: &Path| {
            let text = "1\n00:00:02,300 --> 00:00:09,000\nBeside\n";
            fs::write(folder.join("texts.en.srt"), text).unwrap();
            None
        };
        let screen = Screen::with("800x600", "texts.mp4", &film, &["--at", "0.7"], beside);
        let (window, _) = screen.window();
        see_picture(&screen, window, 16);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        let see = |what: &str, wanted| {
            wait_for(what, || (has_letters(&screen, window) == wanted).then_some(()));
        };
        // Its controls have letters too, and go.
        screen.rest(window);
        let [v, home, end] = [0x76, 0xff50, 0xff57];
        see("no subtitles before any are wanted", false);
        // First those of the file, which has none here, then those of the film, and then none.
        screen.key(v);
        screen.key(end);
        see_picture(&screen, window, 59);
        see("those of the file", true);
        screen.key(v);
        see("none of the film at its end", false);
        for own in "0.7".chars() {
            screen.key(u32::from(own));
        }
        screen.key(0xff0d);
        see_picture(&screen, window, 16);
        see("those of the film", true);
        screen.key(home);
        see_picture(&screen, window, 0);
        see("none at its beginning", false);
        screen.key(0xff53);
        screen.key(home);
        for own in "1.2".chars() {
            screen.key(u32::from(own));
        }
        screen.key(0xff0d);
        see("those of the film again", true);
        screen.key(v);
        see("none after the last", false);
    }

    /// Where a grey film has something white on it, in hundredths of its picture: the first and last column, and the first and last row. The picture is
    /// all that is not black, and whatever is white has grey beside it.
    #[expect(clippy::arithmetic_side_effects, reason = "in a test, a panic is the report")]
    fn white_on_grey(screen: &Screen, window: u32) -> Option<[usize; 4]> {
        let (width, height) = screen.size(window);
        let at =
            screen.x.translate_coordinates(window, screen.root, 0, 0).unwrap().reply().unwrap();
        let format = ImageFormat::Z_PIXMAP;
        let image = screen.x.get_image(format, screen.root, at.dst_x, at.dst_y, width, height, !0);
        let image = image.unwrap().reply().unwrap().data;
        let wide = usize::from(width);
        let around = |is_one: &dyn Fn(u8) -> bool| {
            let all =
                image.chunks(4).enumerate().filter(|own| own.1[..3].iter().all(|own| is_one(*own)));
            all.fold(None, |own: Option<[usize; 4]>, (at, _)| {
                let (x, y) = (at % wide, at / wide);
                let [left, right, top, bottom] = own.unwrap_or([x, x, y, y]);
                Some([left.min(x), right.max(x), top.min(y), bottom.max(y)])
            })
        };
        let film = around(&|own| (100..160).contains(&own))?;
        let white = around(&|own| own > 250)?;
        let part = |own: usize, from: usize, to: usize| {
            own.saturating_sub(from) * 100 / (to - from).max(1)
        };
        Some([
            part(white[0], film[0], film[1]),
            part(white[1], film[0], film[1]),
            part(white[2], film[2], film[3]),
            part(white[3], film[2], film[3]),
        ])
    }

    /// The film is grey, of 160 by 90, and in its first second a disc's subtitles have a white box there of 38 by 18 dots, from (31, 61) on.
    #[test]
    fn subtitles_that_are_pictures_are_seen_where_they_belong() {
        let film = bytes(include_str!("../../helper/films/pictures.mkv.hex"));
        let screen = Screen::with("800x600", "discs.mkv", &film, &["--at", "0.4"], |_| None);
        let (window, _) = screen.window();
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        // The controls have white too, and go.
        screen.rest(window);
        let see = |what: &str, wanted: Option<[usize; 4]>| {
            wait_for(what, || match (white_on_grey(&screen, window), wanted) {
                (None, None) => Some(()),
                (Some(own), Some(wanted)) => own
                    .iter()
                    .zip(wanted)
                    .all(|(own, wanted)| own.abs_diff(wanted) <= 2)
                    .then_some(()),
                _ => None,
            });
        };
        let [v, r, home, right] = [0x76, 0x72, 0xff50, 0xff53];
        see("none before any are wanted", None);
        // But the other one is forced, five seconds on, at (9, 5) and of 22 by 10 dots.
        screen.key(right);
        see("the forced one", Some([5, 19, 5, 17]));
        screen.key(home);
        see("none at the beginning", None);
        screen.key(v);
        see("the box", Some([19, 43, 67, 87]));
        // Clockwise: what was below is on the left.
        screen.key(r);
        see("the box, turned", Some([12, 32, 19, 43]));
        screen.key(right);
        see("the other one, turned", Some([83, 94, 5, 19]));
        screen.key(home);
        see("the first one again", Some([12, 32, 19, 43]));
        screen.key(v);
        see("none after the last", None);
    }

    /// The list is off, the file beside the film, and the film's own.
    #[test]
    fn subtitles_are_chosen_from_a_list() {
        let film = bytes(include_str!("../../helper/films/texts.mp4.hex"));
        let beside = |folder: &Path| {
            let text = "1\n00:00:02,300 --> 00:00:09,000\nBeside\n";
            fs::write(folder.join("texts.en.srt"), text).unwrap();
            None
        };
        let screen = Screen::with("800x600", "texts.mp4", &film, &["--at", "0.7"], beside);
        let (window, _) = screen.window();
        see_picture(&screen, window, 16);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        let [down, up, enter] = [0xff54, 0xff52, 0xff0d];
        let choose = |keys: &[u32]| {
            let (_, height) = screen.size(window);
            // Right of the button for sound: this film has none, and so no slider.
            screen.point(window, 120, height - 62);
            screen.point(window, 121, height - 62);
            // The list is a window of its own. What is typed or clicked before it is there, or while it is still there, goes elsewhere.
            let before = screen.windows();
            screen.click(1);
            wait_for("the list", || (screen.windows() > before).then_some(()));
            for key in keys {
                screen.key(*key);
            }
            wait_for("the list to go", || (screen.windows() == before).then_some(()));
            // The controls have letters too, and go.
            screen.rest(window);
        };
        let see = |what: &str, wanted| {
            wait_for(what, || (has_letters(&screen, window) == wanted).then_some(()));
        };
        // The list is there once it is known what is in it, and so is what the key goes to: those of the film, past the file's.
        screen.rest(window);
        screen.key(0x76);
        screen.key(0x76);
        see("those that the key goes to", true);
        choose(&[up, up, enter]);
        see("none any more", false);
        // Those of the film are read here, and the file's are not.
        choose(&[down, down, enter]);
        see("those of the film", true);
        choose(&[up, enter]);
        see("none of the file here", false);
        choose(&[down, enter]);
        see("those of the film again", true);
        choose(&[up, up, enter]);
        see("none", false);
        // The keyboard is the player's again.
        screen.key(0xff57);
        see_picture(&screen, window, 59);
    }

    #[test]
    fn q_quits() {
        let mut screen = Screen::new("quits.ivf", &bytes(GREYS), &[]);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        screen.key(0x71);
        let end = wait_for("the end of the player", || screen.player.try_wait().unwrap());
        assert!(end.success(), "{end}");
    }

    /// What is in the folder of the test beside its first film.
    fn beside(all: &'static [(&str, &str)]) -> impl FnOnce(&Path) -> Option<Child> {
        move |folder| {
            for (name, film) in all {
                fs::write(folder.join(name), bytes(film)).unwrap();
            }
            None
        }
    }

    /// A list in the folder of its files, between files that are given.
    #[test]
    fn a_list_is_played_where_it_is_given() {
        let more = |folder: &Path| {
            let films = beside(&[("one.ivf", GREYS), ("two!.ivf", GREYS), ("last.ivf", GREYS)]);
            let two = folder.join("two%21.ivf");
            let list = format!("#EXTM3U\r\n#EXTINF:1,A\r\none.ivf\r\nfile://{}\r\n", two.display());
            fs::write(folder.join("all.M3U"), list).unwrap();
            fs::write(folder.join("empty.m3u8"), "#EXTM3U\n").unwrap();
            films(folder)
        };
        let files = ["all.M3U", "empty.m3u8", "last.ivf"];
        let screen = Screen::with("800x600", "first.ivf", &bytes(GREYS), &files, more);
        let (window, _) = screen.window();
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        screen.window_with("first.ivf");
        for name in ["one.ivf", "two!.ivf", "empty.m3u8", "last.ivf"] {
            screen.key(0x6e);
            screen.window_with(name);
        }
    }

    /// By keys, there and back and not past the ends; and each begins at its beginning, in the window as it is.
    #[test]
    fn keys_go_to_the_files_beside() {
        let more = beside(&[("second.ivf", QUARTERS), ("third.ivf", GREYS)]);
        let files = ["--at", "1.2513", "second.ivf", "third.ivf"];
        let screen = Screen::with("800x600", "first.ivf", &bytes(GREYS), &files, more);
        let (window, _) = screen.window_with("first.ivf");
        see_picture(&screen, window, 30);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        screen.rest(window);
        let size = (560, 420);
        let own = ConfigureWindowAux::new().width(560).height(420);
        screen.x.configure_window(window, &own).unwrap().check().unwrap();
        let [n, p, page_up, page_down] = [0x6e, 0x70, 0xff55, 0xff56];
        screen.key(n);
        assert_eq!(screen.window_with("second.ivf").0, window);
        see_quarters(&screen, window, size);
        screen.key(page_down);
        screen.window_with("third.ivf");
        see_picture(&screen, window, 0);
        // There is none after it, and this one stays as it is.
        screen.key(0xff57);
        see_picture(&screen, window, 59);
        screen.key(n);
        screen.key(0x2c);
        see_picture(&screen, window, 58);
        // More quickly than any can be opened.
        for key in [page_up, p, p, n, p] {
            screen.key(key);
        }
        screen.window_with("first.ivf");
        see_picture(&screen, window, 0);
        assert_eq!(screen.size(window), size);
    }

    /// While one plays there are pictures on their way, and there are only four places for them: none may be lost with its film.
    #[test]
    fn files_change_while_they_play() {
        let more = beside(&[("other.ivf", GREYS)]);
        let screen = Screen::playing("800x600", "one.ivf", &bytes(GREYS), &["other.ivf"], more);
        let (window, _) = screen.window();
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        screen.rest(window);
        let [n, p] = [0x6e, 0x70];
        for (key, name) in [(n, "other.ivf"), (p, "one.ivf")].repeat(4) {
            wait_for("a film that plays", || {
                (15..50).contains(&picture(&screen, window)).then_some(())
            });
            screen.key(key);
            screen.window_with(name);
            wait_for("its beginning", || (picture(&screen, window) < 12).then_some(()));
        }
    }

    /// One after the other, and one that is no film does not end it.
    #[test]
    fn files_play_one_after_the_other() {
        let letter = |folder: &Path| {
            fs::write(folder.join("letter.txt"), b"This is no film.").unwrap();
            beside(&[("last.ivf", GREYS)])(folder)
        };
        let files = ["--at", "2", "letter.txt", "last.ivf"];
        let mut screen = Screen::playing("800x600", "first.ivf", &bytes(GREYS), &files, letter);
        let (window, _) = screen.window();
        screen.rest(window);
        screen.window_with("letter.txt");
        screen.window_with("last.ivf");
        // From its beginning to its end, where it stays.
        wait_for("a picture near the beginning", || (picture(&screen, window) < 40).then_some(()));
        see_picture(&screen, window, 59);
        assert!(screen.player.try_wait().unwrap().is_none());
    }

    /// With sound or none, and with a server for it or none, it goes to its end by itself.
    #[test]
    fn a_film_plays_as_it_is_opened() {
        let begun = Instant::now();
        let screen = Screen::playing("800x600", "opened.ivf", &bytes(GREYS), &[], |_| None);
        let (window, _) = screen.window();
        wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
        // 60 pictures of 41.7 ms, but for the last.
        assert!(begun.elapsed() > Duration::from_millis(2400), "{:?}", begun.elapsed());
        let film = bytes(include_str!("../../helper/films/ac3.mp4.hex"));
        let screen = Screen::playing("800x600", "unheard.mp4", &film, &[], |_| None);
        let (window, _) = screen.window();
        wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
    }

    #[test]
    fn a_film_is_heard_as_it_is_opened() {
        let film = bytes(include_str!("../../helper/films/ac3.mp4.hex"));
        let mut recorder = None;
        let beside = |folder: &Path| {
            let server = sound_server(folder);
            recorder = Some(when_loud(folder, 0.05));
            Some(server)
        };
        let screen = Screen::playing("800x600", "heard.mp4", &film, &[], beside);
        let (window, _) = screen.window();
        let (mut recorder, loud) = recorder.unwrap();
        loud.recv_timeout(LONG).unwrap();
        wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
        recorder.kill().unwrap();
        recorder.wait().unwrap();
    }

    /// The first has no sound.
    #[test]
    fn the_next_file_is_heard() {
        let mut recorder = None;
        let more = |folder: &Path| {
            let server = sound_server(folder);
            recorder = Some(when_loud(folder, 0.05));
            beside(&[("next.mp4", include_str!("../../helper/films/ac3.mp4.hex"))])(folder);
            Some(server)
        };
        let files = ["--at", "2", "next.mp4"];
        let screen = Screen::playing("800x600", "silent.ivf", &bytes(GREYS), &files, more);
        let (window, _) = screen.window_with("next.mp4");
        let (mut recorder, loud) = recorder.unwrap();
        loud.recv_timeout(LONG).unwrap();
        wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
        recorder.kill().unwrap();
        recorder.wait().unwrap();
    }

    /// A file of nothing but sound, at 48,000 a second, that stands still at one value.
    fn still(value: i16, count: u32) -> Vec<u8> {
        let bytes = count.checked_mul(4).unwrap();
        let sizes = [bytes.checked_add(36).unwrap(), 16, 192_000, bytes].map(u32::to_le_bytes);
        let ([all, format, second, bytes], rate) = (sizes, 48_000_u32.to_le_bytes());
        let head = [&b"RIFF"[..], &all, b"WAVEfmt ", &format, &[1, 0, 2, 0], &rate, &second];
        let head = [&head.concat()[..], &[4, 0, 16, 0], b"data", &bytes].concat();
        let both = value.to_le_bytes().repeat(2).repeat(usize::try_from(count).unwrap());
        [head, both].concat()
    }

    /// As music goes on that was cut into files. The window follows.
    #[test]
    fn sound_goes_on_into_the_next_file_without_a_gap() {
        let (first, second, count) = (8_000, 16_000, 100_003);
        let mut recorder = None;
        let more = |folder: &Path| {
            let server = sound_server(folder);
            let mut own = Command::new("parec")
                .args(["--device=none.monitor", "--format=s16le", "--rate=48000", "--channels=1"])
                .args(["--latency-msec=100", "--raw"])
                .env("PULSE_SERVER", format!("unix:{}", folder.join(SOCKET).display()))
                .env("HOME", folder)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut from = own.stdout.take().unwrap();
            let (say, heard) = channel();
            thread::spawn(move || {
                let mut own = [0; 2];
                while from.read_exact(&mut own).is_ok() && say.send(i16::from_le_bytes(own)).is_ok()
                {
                }
            });
            recorder = Some((own, heard));
            fs::write(folder.join("second.wav"), still(second, count)).unwrap();
            Some(server)
        };
        let film = still(first, count);
        let screen = Screen::playing("800x600", "first.wav", &film, &["second.wav"], more);
        let (mut recorder, heard) = recorder.unwrap();
        let next = || heard.recv_timeout(LONG).unwrap();
        // The first few come up from silence.
        let is_like = |own: i16, value: i16| own.abs_diff(value) < 3;
        while !is_like(next(), first) {}
        let longs = [first, second].map(|value| {
            let mut long = 1;
            while is_like(next(), value) {
                long = u32::saturating_add(long, 1);
            }
            long
        });
        // The recorder may have taken its first piece, of 100 ms, for silence.
        let [one, two] = longs.map(|own: u32| own.abs_diff(count));
        assert!(one < 10_000 && two < 3, "{longs:?}");
        screen.window_with("second.wav");
        recorder.kill().unwrap();
        recorder.wait().unwrap();
    }

    /// Its left end is silence and its right end is all of it.
    #[test]
    fn the_slider_makes_a_film_silent_and_loud() {
        let film = bytes(include_str!("../../helper/films/ac3.mp4.hex"));
        let beside = |folder: &Path| Some(sound_server(folder));
        let screen = Screen::with("800x600", "slid.mp4", &film, &[], beside);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        let (mut recorder, loud) = when_loud(&screen.folder, 0.001);
        let (_, height) = screen.size(window);
        let line = height - 62;
        // In the smallest window it goes from 80 to 177. It is taken beside its thumb, and dragged past its ends.
        screen.point(window, 150, line);
        screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        screen.point(window, 60, line);
        screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        screen.key(0x20);
        wait_for("the end", || (picture(&screen, window) == 59).then_some(()));
        assert!(loud.try_recv().is_err());
        screen.point(window, 150, line);
        screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        screen.point(window, 240, line);
        screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        // What the server has in hand is still silent, and then over.
        sleep(Duration::from_millis(600));
        screen.key(0x20);
        loud.recv_timeout(LONG).unwrap();
        recorder.kill().unwrap();
        recorder.wait().unwrap();
    }

    #[test]
    fn a_time_can_be_typed() {
        let screen = Screen::new("typed.ivf", &bytes(GREYS), &[]);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        screen.x.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap();
        let [enter, escape, back, end] = [0xff0d, 0xff1b, 0xff08, 0xff57];
        let write = |text: &str| text.bytes().for_each(|own| screen.key(u32::from(own)));
        // As fast as it goes, the point included, which is a key of its own elsewhere.
        write("1.2513");
        screen.key(enter);
        see_picture(&screen, window, 30);
        // The field is gone, so this is the key again.
        write(".");
        see_picture(&screen, window, 31);
        write("g2x");
        screen.key(enter);
        for _ in 0..2 {
            screen.key(back);
        }
        write("0");
        screen.key(enter);
        see_picture(&screen, window, 0);
        write("g1");
        screen.key(escape);
        screen.key(end);
        see_picture(&screen, window, 59);
    }

    /// The pointer is on another part of the screen all the time, as on a second monitor.
    #[test]
    fn the_controls_go_though_the_pointer_is_elsewhere() {
        let screen = Screen::new("rest.ivf", &bytes(GREYS), &[]);
        let (window, _) = screen.window();
        let (_, height) = screen.size(window);
        let is_there =
            || screen.pixel(window, 3, height - 21) != screen.pixel(window, 3, height / 4);
        wait_for("the controls", || is_there().then_some(()));
        wait_for("the film alone", || (!is_there()).then_some(()));
    }

    /// Red and green over blue and white, small, along the shuttle.
    #[test]
    fn the_shuttle_has_stills_of_the_film() {
        let screen = Screen::new("strip.ivf", &bytes(QUARTERS), &[]);
        let (window, _) = screen.window();
        let (width, height) = screen.size(window);
        let mut place = 20;
        wait_for("stills", || {
            // So that the controls stay.
            place = 41 - place;
            screen.point(window, place, 20);
            let has = |line: u16, wanted: [u8; 3]| {
                (width / 2..width).step_by(4).any(|x| {
                    let own = screen.pixel(window, x, height - line);
                    own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 30)
                })
            };
            let is_there = has(42, [0, 0, 255])
                && has(42, [0, 255, 0])
                && has(18, [255, 0, 0])
                && has(18, [255, 255, 255]);
            is_there.then_some(())
        });
    }

    /// Whatever comes on the way, at rest it is the exact picture; and past the ends, the last ones.
    #[test]
    fn the_shuttle_is_dragged_through_the_film() {
        let screen = Screen::new("drag.ivf", &bytes(GREYS), &[]);
        let (window, _) = screen.window();
        see_picture(&screen, window, 0);
        let (width, height) = screen.size(window);
        // The controls come with the pointer.
        screen.point(window, width / 2, height / 2);
        screen.point(window, width / 2, height / 2 + 5);
        let line = height - 21;
        let is_there =
            |_: &Screen| screen.pixel(window, 3, line) != screen.pixel(window, 3, height / 4);
        wait_for("the controls", || is_there(&screen).then_some(()));
        screen.point(window, width / 4 * 3, line);
        screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        wait_for("a later picture", || (picture(&screen, window) > 20).then_some(()));
        // Each movement at once, as a mouse does.
        for x in (0..width / 4 * 3).rev().step_by(3) {
            screen.point(window, x, line);
        }
        see_picture(&screen, window, 0);
        for x in (0..width).step_by(3) {
            screen.point(window, x, line);
        }
        see_picture(&screen, window, 59);
        screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        see_picture(&screen, window, 59);
    }

    /// The window says it, and so does standard error, and the program waits to be closed.
    #[test]
    fn what_is_no_film_is_said() {
        let mut screen = Screen::new("letter.txt", b"Dear reader, this is no film at all.", &[]);
        let (_, title) = screen.window();
        assert_eq!(title, "letter.txt");
        let mut errors = BufReader::new(screen.player.stderr.take().unwrap());
        let mut said = String::new();
        errors.read_line(&mut said).unwrap();
        assert_eq!(said, "capstan: letter.txt: it is no film of a kind that is known here\n");
        assert!(screen.player.try_wait().unwrap().is_none());
    }

    #[test]
    fn without_a_screen_it_ends_with_a_reason() {
        let mut player = Command::new(env!("CARGO_BIN_EXE_capstan"))
            .arg("film.ivf")
            .env("DISPLAY", ":none")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = String::new();
        player.stderr.take().unwrap().read_to_string(&mut said).unwrap();
        assert!(said.starts_with("capstan: ") && said.contains("X server"), "{said}");
        assert_eq!(player.wait().unwrap().code(), Some(1));
    }
}
