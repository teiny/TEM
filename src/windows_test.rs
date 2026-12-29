//! Exercises the production GPUI event loop, input handler and Windows PowerShell.
//! The desktop is required. Input events are injected at the GPUI callback boundary.
use std::{sync::mpsc, time::Instant};

use gpui::{ClipboardItem, EntityInputHandler, KeyDownEvent, Keystroke};

use super::*;

fn enter(view: &mut Tem, window: &mut Window, cx: &mut Context<Tem>) {
    view.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
}

pub(crate) fn visible(view: &Tem) -> String {
    view.active_screen()
        .term
        .grid()
        .display_iter()
        .filter(|cell| {
            !cell
                .flags
                .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
        })
        .map(|cell| cell.c)
        .collect()
}

#[test]
#[ignore = "opens a GPUI window and runs local Windows PowerShell"]
fn desktop_round_trip() {
    let (tx, rx) = mpsc::channel();
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            let bounds = Bounds::centered(None, size(px(960.), px(600.)), cx);
            let options = frame::options("TEM · PowerShell test", bounds);
            let open = cx.open_window(options, |window, cx| cx.new(|cx| Tem::new(Page::Terminal, window, cx)));
            cx.spawn(async move |cx| {
                let handle = open.await.unwrap();
                host_dialog::desktop_test::exercise(handle, cx).await;
                let start = Instant::now();
                let mut step = 0;
                let mut width = 0;
                let mut pending = Instant::now();
                let mut last = Instant::now();
                let mut max_gap = Duration::ZERO;
                while start.elapsed() < Duration::from_secs(30) {
                    cx.background_executor().timer(Duration::from_millis(16)).await;
                    let done = handle.update(cx, |view, window, cx| {
                        let text = visible(view);
                        match step {
                            0 if text.contains("PS ") && view.bounds.size.width > px(0.) => {
                                assert!(!text.contains("example.test"));
                                println!("Prompt after {:?}", start.elapsed());
                                view.replace_text_in_range(None, "Write-Output ('TEM:'+'", window, cx);
                                view.replace_and_mark_text_in_range(None, "zhongwen", None, window, cx);
                                width = view.grid.cols;
                                step = 1;
                            }
                            1 if text.contains("Write-Output") => {
                                assert!(!text.contains("zhongwen"));
                                assert_eq!(view.composition.text, "zhongwen");
                                view.replace_text_in_range(None, "中文", window, cx);
                                view.paste(ClipboardItem::new_string("粘贴".into()), window, cx);
                                view.replace_text_in_range(None, "')", window, cx);
                                enter(view,window,cx);
                                step = 2;
                            }
                            2 if text.contains("TEM:中文粘贴") => {
                                println!("IME and paste round trip OK");
                                window.resize(size(px(300.), px(560.)));
                                step = 3;
                            }
                            3 if view.grid.cols != width => {
                                width = view.grid.cols;
                                view.replace_text_in_range(None, "Write-Output ('COLS:'+[Console]::WindowWidth)", window,cx);
                                enter(view,window,cx);
                                step = 4;
                            }
                            4 if text.contains(&format!("COLS:{width}")) => {
                                println!("Resized shell to {width} columns");
                                view.replace_text_in_range(None, "1..2500 | % { [Console]::WriteLine('row:' + $_); if ($_ % 100 -eq 0) { Start-Sleep -Milliseconds 15 } }", window, cx);
                                enter(view,window,cx);
                                step = 5;
                            }
                            5 if text.contains("row:1") && !text.contains("row:2500") => {
                                pending = Instant::now();
                                last = pending;
                                view.replace_text_in_range(None, "Write-Output ('AFTER:'+'响应')",window,cx);
                                enter(view,window,cx);
                                step = 6;
                            }
                            6 => {
                                max_gap = max_gap.max(last.elapsed());
                                last = Instant::now();
                                if text.contains("AFTER:响应") && text.contains("row:2500") {
                                    println!("2500 rows, queued command returned in {:?}, max poll gap {:?}",pending.elapsed(),max_gap);
                                    view.replace_text_in_range(None,"exit 0",window,cx);
                                    enter(view,window,cx);
                                    step = 7;
                                }
                            }
                            7 if view.session.is_none() => {
                                assert!(view.status.contains("Success"), "{}",view.status);
                                return true;
                            }
                            _ => {}
                        }
                        false
                    }).unwrap();
                    if done {
                        tx.send(()).unwrap();
                        break;
                    }
                }
                println!("Final step {step}");
                // Start from a fresh terminal and empty trust store in each language.
                i18n::set_for_test(true);
                let en = cx.open_window(frame::options("TEM · English test", bounds), |w, cx| {
                    cx.new(|cx| Tem::new(Page::Terminal, w, cx))
                }).await.unwrap();
                host_dialog::desktop_test::exercise(en, cx).await;
                en.update(cx, |_, w, _| w.remove_window()).unwrap();
                println!("English first connection and SFTP round trip OK");
                i18n::set_for_test(false);
                crate::workspace::desktop_test::exercise(cx).await;
                handle.update(cx, |_,window,_| window.remove_window()).unwrap();
            }).detach();
        });
    rx.try_recv().expect("desktop round trip failed");
}

#[test]
#[ignore = "requires Windows PowerShell and ConPTY"]
fn interactive_resize_preserves_prompt() {
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::term::cell::Flags;

    let mut grid = GridSize {
        cols: 100,
        rows: 24,
    };
    let (session, events) = Session::spawn(grid.cols, grid.rows).unwrap();
    let mut screen = Screen::new(grid);
    let snapshot = |s: &Screen| {
        s.term
            .grid()
            .display_iter()
            .filter(|cell| !cell.c.is_whitespace() && !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
            .map(|cell| cell.c)
            .collect::<String>()
    };
    let pump = |s: &mut Screen| {
        while let Ok(output) = events.try_recv() {
            let Output::Data(bytes) = output else {
                panic!("PowerShell exited early")
            };
            session.write(&s.feed(&bytes));
        }
        std::thread::sleep(Duration::from_millis(4));
    };
    let wait_for = |s: &mut Screen, suffix: &str| {
        let start = Instant::now();
        while !snapshot(s).ends_with(suffix) {
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "prompt timed out"
            );
            pump(s);
        }
    };
    wait_for(&mut screen, ">");
    session.write(b"function prompt { 'PS C:\\Demo\\terminal> ' }; Clear-Host\r");
    wait_for(&mut screen, "PSC:\\Demo\\terminal>");
    session.write("echo 中文测试\r".as_bytes());
    wait_for(&mut screen, "中文测试中文测试PSC:\\Demo\\terminal>");
    session.write("echo 中文".as_bytes());
    wait_for(&mut screen, "PSC:\\Demo\\terminal>echo中文");
    let history = screen.term.history_size();
    let before = snapshot(&screen);

    // Model dragging across the edge of a double-width glyph and pausing
    // at several widths. Repainting must not add fragments to scrollback.
    for cols in (18..=65)
        .rev()
        .chain(19..=55)
        .chain((30..=54).rev())
        .chain([100])
    {
        grid.cols = cols;
        let pause = matches!(cols, 18 | 30 | 35 | 55 | 100);
        let start = Instant::now();
        loop {
            if screen.resize(grid) {
                session.resize(grid.cols, grid.rows);
            }
            pump(&mut screen);
            if !pause || start.elapsed() >= Duration::from_millis(250) {
                break;
            }
        }
        if pause {
            assert_eq!(screen.term.columns(), cols as usize);
            assert_eq!(snapshot(&screen), before, "screen at {cols} columns");
            assert_eq!(
                screen.term.history_size(),
                history,
                "scrollback at {cols} columns"
            );
        }
    }
    session.write("正常\r".as_bytes());
    wait_for(&mut screen, "echo中文正常中文正常PSC:\\Demo\\terminal>");
}
