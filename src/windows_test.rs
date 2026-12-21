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

fn visible(view: &Tem) -> String {
    view.screen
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
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(960.), px(600.)), cx))),
                titlebar: Some(TitlebarOptions { title: Some("TEM · PowerShell test".into()), ..Default::default() }),
                ..Default::default()
            };
            let open = cx.open_window(options, |window, cx| cx.new(|cx| Tem::new(window, cx)));
            cx.spawn(async move |cx| {
                let handle = open.await.unwrap();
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
                                window.resize(size(px(800.), px(480.)));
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
                handle.update(cx, |_,window,_| window.remove_window()).unwrap();
            }).detach();
        });
    rx.try_recv().expect("desktop round trip failed");
}
