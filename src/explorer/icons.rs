use crate::appearance::{px, rgb};
use gpui::{IntoElement, PathBuilder, Styled, canvas, point};

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Add,
    AddFolder,
    More,
    Bookmark,
    Files,
    Terminal,
    Settings,
    Remote,
    Host,
    Sidebar,
    SplitRight,
    SplitDown,
    Minimize,
    Maximize,
    Restore,
    Folder,
    Check,
    File,
    Link,
    Up,
    Upload,
    Download,
    Refresh,
    Close,
    Right,
    Down,
    Open,
}

pub(crate) fn icon(kind: Icon, size: f32, color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let unit = px(size / 24.);
            let at = |x: u8, y: u8| bounds.origin + point(unit * f32::from(x), unit * f32::from(y));
            let mut path = PathBuilder::stroke(px((size / 15.).max(1.2)));
            let mut line = |x, y, points: &[(u8, u8)]| {
                path.move_to(at(x, y));
                for &(x, y) in points {
                    path.line_to(at(x, y));
                }
            };
            match kind {
                Icon::Add => {
                    line(4, 12, &[(20, 12)]);
                    line(12, 4, &[(12, 20)]);
                }
                Icon::AddFolder => {
                    line(
                        11,
                        20,
                        &[(2, 20), (2, 4), (9, 4), (12, 7), (22, 7), (22, 12)],
                    );
                    line(13, 17, &[(23, 17)]);
                    line(18, 12, &[(18, 22)]);
                }
                Icon::More => {
                    for x in [4, 11, 18] {
                        line(x, 12, &[(x + 2, 12)]);
                    }
                }
                Icon::Bookmark => line(5, 3, &[(19, 3), (19, 21), (12, 16), (5, 21), (5, 3)]),
                Icon::Files => {
                    line(6, 17, &[(3, 17), (3, 2), (15, 2), (15, 5)]);
                    line(8, 7, &[(16, 7), (21, 12), (21, 22), (8, 22), (8, 7)]);
                    line(16, 7, &[(16, 12), (21, 12)]);
                }
                Icon::Terminal => {
                    line(2, 4, &[(22, 4), (22, 20), (2, 20), (2, 4)]);
                    line(6, 8, &[(10, 12), (6, 16)]);
                    line(12, 16, &[(18, 16)]);
                }
                Icon::Settings => {
                    line(
                        10,
                        2,
                        &[
                            (14, 2),
                            (15, 5),
                            (17, 6),
                            (20, 5),
                            (22, 9),
                            (20, 11),
                            (20, 13),
                            (22, 15),
                            (20, 19),
                            (17, 18),
                            (15, 19),
                            (14, 22),
                            (10, 22),
                            (9, 19),
                            (7, 18),
                            (4, 19),
                            (2, 15),
                            (4, 13),
                            (4, 11),
                            (2, 9),
                            (4, 5),
                            (7, 6),
                            (9, 5),
                            (10, 2),
                        ],
                    );
                    path.move_to(at(12, 9));
                    for y in [15, 9] {
                        path.arc_to(point(unit * 3., unit * 3.), px(0.), false, true, at(12, y));
                    }
                }
                Icon::Remote => {
                    line(3, 3, &[(12, 12), (3, 21)]);
                    line(22, 6, &[(16, 12), (22, 18)]);
                }
                Icon::Host => {
                    line(2, 4, &[(22, 4), (22, 17), (2, 17), (2, 4)]);
                    line(12, 17, &[(12, 21)]);
                    line(6, 21, &[(18, 21)]);
                }
                Icon::Sidebar => {
                    line(2, 3, &[(22, 3), (22, 21), (2, 21), (2, 3)]);
                    line(9, 3, &[(9, 21)]);
                }
                Icon::SplitRight | Icon::SplitDown => {
                    line(3, 4, &[(21, 4), (21, 20), (3, 20), (3, 4)]);
                    if matches!(kind, Icon::SplitRight) {
                        line(12, 4, &[(12, 20)]);
                    } else {
                        line(3, 12, &[(21, 12)]);
                    }
                }
                Icon::Minimize => line(5, 12, &[(19, 12)]),
                Icon::Maximize => line(5, 5, &[(19, 5), (19, 19), (5, 19), (5, 5)]),
                Icon::Restore => {
                    line(5, 9, &[(15, 9), (15, 19), (5, 19), (5, 9)]);
                    line(9, 9, &[(9, 5), (19, 5), (19, 15), (15, 15)]);
                }
                Icon::Folder => line(2, 4, &[(9, 4), (12, 7), (22, 7), (22, 20), (2, 20), (2, 4)]),
                Icon::Check => line(3, 12, &[(9, 18), (21, 6)]),
                Icon::File => {
                    line(5, 2, &[(14, 2), (19, 7), (19, 22), (5, 22), (5, 2)]);
                    line(14, 2, &[(14, 7), (19, 7)]);
                }
                Icon::Link => {
                    line(10, 5, &[(3, 5), (3, 21), (19, 21), (19, 14)]);
                    line(13, 3, &[(21, 3), (21, 11)]);
                    line(9, 15, &[(21, 3)]);
                }
                Icon::Up => {
                    line(4, 12, &[(12, 4), (20, 12)]);
                    line(12, 4, &[(12, 21)]);
                }
                Icon::Upload | Icon::Download => {
                    let (tail, tip, wing) = if matches!(kind, Icon::Upload) {
                        (16, 3, 9)
                    } else {
                        (3, 16, 10)
                    };
                    line(12, tail, &[(12, tip)]);
                    line(6, wing, &[(12, tip), (18, wing)]);
                    line(3, 16, &[(3, 21), (21, 21), (21, 16)]);
                }
                Icon::Refresh => {
                    line(20, 2, &[(20, 9), (13, 9)]);
                    path.move_to(at(20, 15));
                    path.arc_to(point(unit * 8.5, unit * 8.5), px(0.), true, true, at(20, 9));
                }
                Icon::Close => {
                    line(5, 5, &[(19, 19)]);
                    line(19, 5, &[(5, 19)]);
                }
                Icon::Right => line(9, 5, &[(16, 12), (9, 19)]),
                Icon::Down => line(5, 9, &[(12, 16), (19, 9)]),
                Icon::Open => {
                    line(2, 20, &[(2, 4), (9, 4), (12, 7), (20, 7), (20, 11)]);
                    line(2, 20, &[(6, 11), (23, 11), (19, 20), (2, 20)]);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(color));
            }
        },
    )
    .size(px(size))
    .flex_none()
}
