//! The real program in a real window, on a virtual X server. It needs `capstan-helper` beside it,
//! which `cargo test --workspace` builds.

// A module of tests, so that clippy.toml's exemptions reach its helpers too.
#[cfg(test)]
mod window {
    use std::fs;
    use std::io::{BufRead as _, BufReader, Read as _};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{
        AtomEnum, ConfigureWindowAux, ConnectionExt as _, ImageFormat, MapState,
    };
    use x11rb::rust_connection::RustConnection;

    /// Far longer than anything here takes, on a loaded machine too.
    const LONG: Duration = Duration::from_secs(20);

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
        x: RustConnection,
        root: u32,
        folder: PathBuf,
    }

    impl Drop for Screen {
        fn drop(&mut self) {
            for child in [&mut self.player, &mut self.server] {
                drop(child.kill());
                drop(child.wait());
            }
            drop(fs::remove_dir_all(&self.folder));
        }
    }

    impl Screen {
        fn new(name: &str, film: &[u8], more: &[&str]) -> Self {
            let folder =
                std::env::temp_dir().join(format!("capstan-{}-{name}", std::process::id()));
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join(name), film).unwrap();
            let mut server = Command::new("Xvfb")
                .args(["-displayfd", "1", "-screen", "0", "800x600x24", "-nolisten", "tcp"])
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
                .env("DISPLAY", &display)
                .env("XDG_CACHE_HOME", &folder)
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            Self { server, player, x, root, folder }
        }

        /// The player's window, once it can be seen, and its title.
        fn window(&self) -> (u32, String) {
            wait_for("a window", || {
                let children = self.x.query_tree(self.root).ok()?.reply().ok()?.children;
                children.into_iter().find_map(|own| {
                    let state = self.x.get_window_attributes(own).ok()?.reply().ok()?.map_state;
                    let name = AtomEnum::WM_NAME;
                    let title = self.x.get_property(false, own, name, AtomEnum::ANY, 0, 200);
                    let title =
                        String::from_utf8_lossy(&title.ok()?.reply().ok()?.value).into_owned();
                    (state == MapState::VIEWABLE && title.contains("Capstan"))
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

        fn see(&self, window: u32, (x, y): (u16, u16), wanted: [u8; 3]) {
            wait_for("the picture", || {
                let own = self.pixel(window, x, y);
                own.iter().zip(&wanted).all(|(a, b)| a.abs_diff(*b) <= 12).then_some(())
            });
        }
    }

    /// The 31st picture of 60 has a light of 110, which is 109 of 255.
    #[test]
    fn it_shows_the_picture_of_the_time_that_is_asked_for() {
        let screen = Screen::new("greys.ivf", &bytes(GREYS), &["--at", "1.2513"]);
        let (window, title) = screen.window();
        assert_eq!(title, "greys.ivf - Capstan");
        wait_for("the picture", || {
            let own = screen.pixel(window, 5, 5);
            // 3 of light, or 3.5 here, are one picture.
            own.iter().all(|own| own.abs_diff(109) <= 1).then_some(())
        });
    }

    #[test]
    fn the_window_is_as_large_as_the_film_and_has_its_colours() {
        let screen = Screen::new("quarters.ivf", &bytes(QUARTERS), &[]);
        let (window, _) = screen.window();
        let (width, height) = screen.size(window);
        assert_eq!((width, height), (64, 48));
        let (left, right) = (16, 48);
        screen.see(window, (left, 12), [0, 0, 255]);
        screen.see(window, (right, 12), [0, 255, 0]);
        screen.see(window, (left, 36), [255, 0, 0]);
        screen.see(window, (right, 36), [255, 255, 255]);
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

    /// 1600 by 1200 on a screen of half that.
    #[test]
    fn a_film_larger_than_the_screen_opens_in_a_window_that_fits() {
        let film = include_str!("../../helper/films/quarters-large.mp4.hex");
        let screen = Screen::new("large.mp4", &bytes(film), &[]);
        let (window, _) = screen.window();
        let (width, height) = screen.size(window);
        assert!(width <= 800 && height <= 600 && width > 400, "{width} by {height}");
        assert!((width / 4 * 3).abs_diff(height) <= 3, "{width} by {height}");
        see_quarters(&screen, window, (width, height));
    }

    #[test]
    fn the_picture_follows_the_window() {
        let screen = Screen::new("follows.ivf", &bytes(QUARTERS), &[]);
        let (window, _) = screen.window();
        // More often than there are buffers.
        for (width, height) in
            [(400, 300), (120, 90), (600, 450), (200, 150), (240, 180), (560, 420)]
        {
            let size = ConfigureWindowAux::new().width(u32::from(width)).height(u32::from(height));
            screen.x.configure_window(window, &size).unwrap().check().unwrap();
            see_quarters(&screen, window, (width, height));
        }
    }

    /// The window says it, and so does standard error, and the program waits to be closed.
    #[test]
    fn what_is_no_film_is_said() {
        let mut screen = Screen::new("letter.txt", b"Dear reader, this is no film at all.", &[]);
        let (_, title) = screen.window();
        assert_eq!(title, "letter.txt - Capstan");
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
