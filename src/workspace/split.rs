//! Leaves follow the tab's pane vector. Splitting inserts the next leaf and
//! closing promotes the sibling subtree without moving any other session.
use gpui::{Bounds, Pixels, Size, px};

const GAP: Pixels = px(5.);

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Axis {
    Right,
    Down,
}

#[derive(Default, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum Tree {
    #[default]
    Leaf,
    Split {
        axis: Axis,
        ratio: f32,
        children: Box<[Tree; 2]>,
    },
}

#[derive(Default)]
pub(super) struct Layout {
    pub panes: Vec<Bounds<Pixels>>,
    pub dividers: Vec<Divider>,
}

#[derive(Clone, Copy)]
pub(super) struct Divider {
    pub axis: Axis,
    pub bounds: Bounds<Pixels>,
    // Each gap between consecutive leaves belongs to exactly one split.
    boundary: usize,
    ratio: f32,
    start: Pixels,
    available: Pixels,
    min: Pixels,
    max: Pixels,
}

impl Axis {
    fn span(self, size: Size<Pixels>) -> Pixels {
        match self {
            Self::Right => size.width,
            Self::Down => size.height,
        }
    }

    fn slice(self, mut rect: Bounds<Pixels>, offset: Pixels, length: Pixels) -> Bounds<Pixels> {
        match self {
            Self::Right => {
                rect.origin.x += offset;
                rect.size.width = length;
            }
            Self::Down => {
                rect.origin.y += offset;
                rect.size.height = length;
            }
        }
        rect
    }
}

impl Tree {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Leaf => true,
            Self::Split {
                ratio, children, ..
            } => *ratio > 0. && *ratio < 1. && children.iter().all(Tree::valid),
        }
    }

    pub(super) fn count(&self) -> usize {
        match self {
            Self::Leaf => 1,
            Self::Split { children, .. } => children[0].count() + children[1].count(),
        }
    }

    pub(super) fn split(&mut self, index: usize, axis: Axis) {
        match self {
            Self::Leaf if index == 0 => {
                *self = Self::Split {
                    axis,
                    ratio: 0.5,
                    children: Box::new([Self::Leaf, Self::Leaf]),
                };
            }
            Self::Leaf => {}
            Self::Split { children, .. } => {
                let left = children[0].count();
                if index < left {
                    children[0].split(index, axis);
                } else {
                    children[1].split(index - left, axis);
                }
            }
        }
    }

    pub(super) fn close(&mut self, index: usize) {
        let Self::Split { children, .. } = self else {
            return;
        };
        let left = children[0].count();
        let (child, local) = if index < left {
            (0, index)
        } else {
            (1, index - left)
        };
        if local == 0 && matches!(children[child], Self::Leaf) {
            *self = std::mem::take(&mut children[1 - child]);
        } else {
            children[child].close(local);
        }
    }

    fn minimum(&self, along: Axis) -> Pixels {
        match self {
            Self::Leaf => match along {
                Axis::Right => px(160.),
                Axis::Down => px(95.),
            },
            Self::Split { axis, children, .. } => {
                let [a, b] = children.each_ref().map(|c| c.minimum(along));
                if *axis == along {
                    a + GAP + b
                } else {
                    a.max(b)
                }
            }
        }
    }

    pub(super) fn layout(&self, mut size: Size<Pixels>) -> Layout {
        size.width = size.width.max(Pixels::ZERO);
        size.height = size.height.max(Pixels::ZERO);
        let mut layout = Layout::default();
        self.place(Bounds::new(Default::default(), size), &mut layout);
        layout
    }

    fn place(&self, rect: Bounds<Pixels>, layout: &mut Layout) {
        let Self::Split {
            axis,
            ratio,
            children,
        } = self
        else {
            layout.panes.push(rect);
            return;
        };
        let span = axis.span(rect.size);
        let gap = GAP.min(span);
        let available = span - gap;
        let [a, b] = children.each_ref().map(|c| c.minimum(*axis));
        let (min, max) = if available >= a + b {
            (a, available - b)
        } else {
            // Constrain both subtrees proportionally until the window grows.
            // Never overwrite the user's ratio just because space is tight.
            let compressed = (available * (a / (a + b))).round().min(available);
            (compressed, compressed)
        };
        let start = (available * *ratio).round().clamp(min, max);
        layout.dividers.push(Divider {
            axis: *axis,
            bounds: axis.slice(rect, start, gap),
            boundary: layout.panes.len() + children[0].count(),
            ratio: *ratio,
            start,
            available,
            min,
            max,
        });
        children[0].place(axis.slice(rect, Pixels::ZERO, start), layout);
        children[1].place(axis.slice(rect, start + gap, available - start), layout);
    }

    pub(super) fn drag(&mut self, mut divider: Divider, delta: Pixels) {
        let Self::Split {
            axis,
            ratio,
            children,
        } = self
        else {
            return;
        };
        let left = children[0].count();
        match divider.boundary.cmp(&left) {
            std::cmp::Ordering::Less => children[0].drag(divider, delta),
            std::cmp::Ordering::Greater => {
                divider.boundary -= left;
                children[1].drag(divider, delta);
            }
            std::cmp::Ordering::Equal if *axis == divider.axis && divider.min < divider.max => {
                let pos = (divider.start + delta)
                    .round()
                    .clamp(divider.min, divider.max);
                *ratio = if pos == divider.start {
                    divider.ratio
                } else {
                    pos / divider.available
                };
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn split_insert_and_close_keep_preorder_and_promote_the_sibling() {
        let mut tree = Tree::default();
        let viewport = size(px(1005.), px(405.));
        tree.split(0, Axis::Right);
        tree.split(0, Axis::Down);
        let layout = tree.layout(viewport);
        assert_eq!(
            layout.panes,
            [
                rect(0., 0., 500., 200.),
                rect(0., 205., 500., 200.),
                rect(505., 0., 500., 405.),
            ]
        );
        assert_eq!(layout.dividers[0].bounds, rect(500., 0., 5., 405.));
        assert_eq!(layout.dividers[1].bounds, rect(0., 200., 500., 5.));
        tree.drag(layout.dividers[1], px(80.));
        tree.close(2);
        assert_eq!(
            tree.layout(viewport).panes,
            [rect(0., 0., 1005., 280.), rect(0., 285., 1005., 120.),]
        );
        tree.close(0);
        assert_eq!(tree.layout(viewport).panes, [rect(0., 0., 1005., 405.)]);
    }

    #[test]
    fn drag_uses_the_initial_position_and_scales_after_resize() {
        let mut tree = Tree::default();
        let viewport = size(px(1005.), px(405.));
        tree.split(0, Axis::Right);
        tree.split(1, Axis::Down);
        let layout = tree.layout(viewport);
        let root = layout.dividers[0];
        tree.drag(root, px(100.));
        tree.drag(root, px(150.));
        assert_eq!(tree.layout(viewport).panes[0].size.width, px(650.));
        tree.drag(layout.dividers[1], px(-1000.));
        assert_eq!(tree.layout(viewport).panes[1].size.height, px(95.));
        let large = tree.layout(size(px(2005.), px(805.)));
        assert_eq!(large.panes[1], rect(1305., 0., 700., 190.));
        tree.drag(root, Pixels::ZERO);
        assert_eq!(tree.layout(viewport).panes[0].size.width, px(500.));
    }

    #[test]
    fn nested_minimums_and_tiny_widths_preserve_the_saved_ratio() {
        let mut tree = Tree::default();
        tree.split(0, Axis::Right);
        tree.split(1, Axis::Right);
        let viewport = size(px(1005.), px(405.));
        tree.drag(tree.layout(viewport).dividers[0], px(1000.));
        let normal = tree.layout(viewport);
        assert_eq!(normal.panes[0].size.width, px(675.));
        assert_eq!(normal.panes[1].size.width, px(160.));
        assert_eq!(normal.panes[2].size.width, px(160.));
        for width in [0., 3., 10., 161., 400.] {
            let layout = tree.layout(size(px(width), Pixels::ZERO));
            let mut edge = Pixels::ZERO;
            for (i, pane) in layout.panes.iter().enumerate() {
                assert_eq!(pane.left(), edge);
                assert!(pane.size.width >= Pixels::ZERO);
                edge = pane.right();
                if let Some(divider) = layout.dividers.get(i) {
                    assert_eq!(divider.bounds.left(), edge);
                    edge = divider.bounds.right();
                    tree.drag(*divider, px(-1000.));
                }
            }
            assert_eq!(edge, px(width));
        }
        assert_eq!(tree.layout(viewport).panes, normal.panes);
    }
}
