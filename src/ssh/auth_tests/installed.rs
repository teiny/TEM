//! Exercise the installed binary through its own Windows message queue.
use super::*;
use std::{
    fs,
    path::PathBuf,
    process::{Child, Command},
    ptr,
};
use tokio::time::sleep;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    UI::{
        Controls::TDM_CLICK_BUTTON,
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::VK_RETURN,
        WindowsAndMessaging::{
            EnumWindows, GW_ENABLEDPOPUP, GetClientRect, GetWindow, GetWindowThreadProcessId,
            IDCANCEL, IDOK, IsWindowVisible, PostMessageW, WM_CHAR, WM_CLOSE, WM_KEYDOWN, WM_KEYUP,
            WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
        },
    },
};

struct TestKey {
    store: HostStore,
    endpoint: Endpoint,
    public: PublicKey,
}

impl Drop for TestKey {
    fn drop(&mut self) {
        // Never remove an entry replaced by another instance during the test.
        if self.store.load(&self.endpoint).ok().flatten().as_ref() == Some(&self.public) {
            let _ = fs::remove_file(self.store.path(&self.endpoint));
        }
    }
}

struct Desktop {
    child: Child,
    window: HWND,
}

impl Desktop {
    fn owns(&self, window: HWND) -> bool {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        pid == self.child.id()
    }

    async fn open(path: PathBuf) -> Self {
        unsafe extern "system" fn find(window: HWND, data: isize) -> i32 {
            // EnumWindows invokes this synchronously with our live Desktop pointer.
            let app = unsafe { &mut *(data as *mut Desktop) };
            let mut bounds = RECT::default();
            if app.owns(window)
                && unsafe { IsWindowVisible(window) } != 0
                && unsafe { GetClientRect(window, &mut bounds) } != 0
                && bounds.right > 500
                && bounds.bottom > 200
            {
                app.window = window;
                return 0;
            }
            1
        }

        let mut app = Self {
            child: Command::new(path)
                .env_remove("TEM_INSTALLED_EXE")
                .spawn()
                .unwrap(),
            window: ptr::null_mut(),
        };
        while app.window.is_null() {
            assert!(
                app.child.try_wait().unwrap().is_none(),
                "TEM exited at startup"
            );
            unsafe { EnumWindows(Some(find), ptr::from_mut(&mut app) as isize) };
            sleep(Duration::from_millis(100)).await;
        }
        // The window can be visible before GPUI has painted the first frame.
        sleep(Duration::from_millis(800)).await;
        app
    }

    fn post(&mut self, message: u32, wparam: usize, lparam: isize) {
        assert!(self.child.try_wait().unwrap().is_none() && self.owns(self.window));
        assert_ne!(
            unsafe { PostMessageW(self.window, message, wparam, lparam) },
            0
        );
    }

    async fn click(&mut self, x: i32, y: i32) {
        let point = ((y << 16) | x) as isize;
        self.post(WM_PAINT, 0, 0);
        self.post(WM_MOUSEMOVE, 0, point);
        self.post(WM_LBUTTONDOWN, 1, point);
        self.post(WM_LBUTTONUP, 0, point);
        sleep(Duration::from_millis(300)).await;
    }

    async fn submit(&mut self, text: &str) {
        // GPUI registers the focused field's input handler during paint.
        // Queue that frame ahead of WM_CHAR even when vsync is throttled.
        self.post(WM_PAINT, 0, 0);
        for unit in text.encode_utf16() {
            self.post(WM_CHAR, unit as usize, 1);
        }
        self.post(WM_KEYDOWN, VK_RETURN as usize, 0x001c0001);
        self.post(WM_KEYUP, VK_RETURN as usize, 0xc01c0001u32 as isize);
        sleep(Duration::from_millis(300)).await;
    }

    async fn close_with_answer(&mut self, button: i32) {
        self.post(WM_CLOSE, 0, 0);
        loop {
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "missing exit confirmation"
            );
            // Only respond to a dialog owned by the TEM instance under test.
            let popup = unsafe { GetWindow(self.window, GW_ENABLEDPOPUP) };
            if popup != self.window && self.owns(popup) && unsafe { IsWindowVisible(popup) } != 0 {
                assert_ne!(
                    unsafe { PostMessageW(popup, TDM_CLICK_BUTTON as u32, button as usize, 0) },
                    0
                );
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // On timeout or panic only terminate the process handle we spawned.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[tokio::test]
#[ignore = "requires an installed TEM and an interactive Windows desktop"]
async fn installed_desktop_round_trip() {
    let path = PathBuf::from(std::env::var_os("TEM_INSTALLED_EXE").expect("set TEM_INSTALLED_EXE"));
    assert!(path.is_absolute() && path.is_file());
    assert!(
        path.file_name()
            .unwrap()
            .eq_ignore_ascii_case(std::ffi::OsStr::new("tem.exe"))
    );
    timeout(Duration::from_secs(35), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let host = key();
        let store = HostStore::local().unwrap();
        let endpoint = Endpoint::parse(&address).unwrap();
        assert!(
            store.load(&endpoint).unwrap().is_none(),
            "host already trusted"
        );
        let key_path = store.path(&endpoint);
        store.save(&endpoint, host.public_key()).unwrap();
        let trusted = TestKey {
            store,
            endpoint,
            public: host.public_key().clone(),
        };
        let config = Arc::new(server::Config {
            keys: vec![host],
            ..Default::default()
        });
        let account = Account {
            password: Zeroizing::new(format!("tem{:032x}", rand::random::<u128>())),
            public_key: key().public_key().clone(),
            contacted: Arc::default(),
        };
        let mut app = Desktop::open(path).await;
        let mut bounds = RECT::default();
        assert_ne!(unsafe { GetClientRect(app.window, &mut bounds) }, 0);
        let dpi = unsafe { GetDpiForWindow(app.window) } as i32;
        assert!(dpi > 0 && bounds.right * 96 >= 640 * dpi);

        // Fresh installs start on Welcome. Focus a terminal first so Explorer
        // and the manual SSH dialog belong to the same tab.
        app.click(24 * dpi / 96, 107 * dpi / 96).await;
        app.click(24 * dpi / 96, 59 * dpi / 96).await;
        app.click(24 * dpi / 96, bounds.bottom - 11 * dpi / 96)
            .await;
        app.submit(&address).await;
        let (stream, _) = timeout(Duration::from_secs(8), listener.accept())
            .await
            .expect("no SSH host key probe from TEM")
            .unwrap();
        let probe = account.connection(Terminal::Disabled, Service::Disabled);
        let session = server::run_stream(config.clone(), stream, probe)
            .await
            .unwrap();
        let _ = session.await;
        assert!(!account.contacted.load(Ordering::SeqCst));

        // The address bar goes directly to login after a trusted host probe.
        sleep(Duration::from_millis(400)).await;
        app.submit(USER).await;
        app.submit(&account.password).await;
        let (stream, _) = timeout(Duration::from_secs(8), listener.accept())
            .await
            .expect("no SSH login from TEM after host key verification")
            .unwrap();
        let (started, listing) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let service = Service::with_pauses(Some((started, paused)), None);
        let login = account.connection(Terminal::Echo(2), service);
        let mut session = server::run_stream(config, stream, login).await.unwrap();
        listing
            .await
            .expect("expected SFTP after SSH login and PTY allocation");
        assert!(account.contacted.load(Ordering::SeqCst));
        resume.send(()).unwrap();

        app.close_with_answer(IDCANCEL).await;
        assert!(
            timeout(Duration::from_millis(500), &mut session)
                .await
                .is_err(),
            "cancel disconnected SSH"
        );
        app.close_with_answer(IDOK).await;
        loop {
            if let Some(status) = app.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
        let _ = session.await;
        drop(trusted);
        assert!(
            !key_path.try_exists().unwrap(),
            "test host key still present"
        );
    })
    .await
    .expect("installed TEM did not complete the SSH/SFTP test in time");
}
