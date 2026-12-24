//! Shared geometry for a live preview and its eventual commit. No view state lives here.
use crate::{
    dock_widths::{Dock, DockVisibility},
    split_layout::{ACROSS_MIN_WIDTH, Axis, DIVIDER},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn workspace(width: f32, height: f32) -> Self {
        Self {
            x: 0.,
            y: 0.,
            width,
            height,
        }
    }

    fn valid(self) -> bool {
        [self.x, self.y, self.width, self.height]
            .into_iter()
            .all(f32::is_finite)
            && self.width >= 0.
            && self.height >= 0.
    }

    fn extent(self, axis: Axis) -> f32 {
        match axis {
            Axis::Across => self.width,
            Axis::Down => self.height,
        }
    }

    fn with_extent(mut self, axis: Axis, size: f32) -> Self {
        match axis {
            Axis::Across => self.width = size,
            Axis::Down => self.height = size,
        }
        self
    }

    fn advance(mut self, axis: Axis, distance: f32) -> Self {
        match axis {
            Axis::Across => self.x += distance,
            Axis::Down => self.y += distance,
        }
        self
    }

    fn distances(self, x: f32, y: f32) -> [f32; 4] {
        [
            x - self.x,
            self.x + self.width - x,
            y - self.y,
            self.y + self.height - y,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Panel {
    Files,
    Dock(Dock),
    Tree,
}

impl Panel {
    const ALL: [Self; 3] = [
        Self::Files,
        Self::Dock(Dock::Places),
        Self::Dock(Dock::Details),
    ];

    fn index(self) -> usize {
        match self {
            Self::Files => 0,
            Self::Dock(Dock::Places) => 1,
            Self::Dock(Dock::Details) => 2,
            Self::Tree => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Across,
            Self::Top | Self::Bottom => Axis::Down,
        }
    }

    fn leading(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }

    fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Workspace,
    Panel(Panel),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
enum Node {
    Leaf(Panel),
    Split {
        edge: Edge,
        preferred: f32,
        attached: Box<Node>,
        rest: Box<Node>,
    },
}

impl Node {
    fn join(rest: Self, attached: Self, edge: Edge, preferred: f32) -> Self {
        Self::Split {
            edge,
            preferred,
            attached: Box::new(attached),
            rest: Box::new(rest),
        }
    }

    fn detach(self, panel: Panel) -> Option<Self> {
        match self {
            Self::Leaf(leaf) => (leaf != panel).then_some(self),
            Self::Split {
                edge,
                preferred,
                attached,
                rest,
            } => match (attached.detach(panel), rest.detach(panel)) {
                (Some(attached), Some(rest)) => Some(Self::join(rest, attached, edge, preferred)),
                (attached, rest) => attached.or(rest),
            },
        }
    }

    fn insert(self, target: Panel, dock: Panel, edge: Edge, preferred: f32) -> Self {
        match self {
            Self::Leaf(panel) if panel == target => {
                Self::join(self, Self::Leaf(dock), edge, preferred)
            }
            Self::Leaf(_) => self,
            Self::Split {
                edge: old_edge,
                preferred: old_preferred,
                attached,
                rest,
            } => Self::join(
                rest.insert(target, dock, edge, preferred),
                attached.insert(target, dock, edge, preferred),
                old_edge,
                old_preferred,
            ),
        }
    }

    fn validated_leaves(&self, depth: u8, max_depth: u8) -> Option<u8> {
        if depth > max_depth {
            return None;
        }
        match self {
            Self::Leaf(panel) => Some(1 << panel.index()),
            Self::Split {
                preferred,
                attached,
                rest,
                ..
            } => {
                if !preferred.is_finite() || *preferred <= 0. {
                    return None;
                }
                let a = attached.validated_leaves(depth + 1, max_depth)?;
                let b = rest.validated_leaves(depth + 1, max_depth)?;
                (a & b == 0).then_some(a | b)
            }
        }
    }

    fn minimum(&self, axis: Axis, split_files: bool) -> f32 {
        match self {
            Self::Leaf(Panel::Files) => match (axis, split_files) {
                (Axis::Across, true) => ACROSS_MIN_WIDTH,
                (Axis::Across, false) => 416.,
                (Axis::Down, _) => 180.,
            },
            Self::Leaf(Panel::Dock(dock)) => match axis {
                Axis::Across => dock.min(),
                Axis::Down => 100.,
            },
            Self::Leaf(Panel::Tree) => match axis {
                Axis::Across => Dock::Places.min(),
                Axis::Down => 100.,
            },
            Self::Split {
                edge,
                attached,
                rest,
                ..
            } => {
                let a = attached.minimum(axis, split_files);
                let b = rest.minimum(axis, split_files);
                if edge.axis() == axis {
                    a + b + DIVIDER
                } else {
                    a.max(b)
                }
            }
        }
    }

    fn measure(&self, rect: Rect, split_files: bool, slots: &mut Geometry) {
        match self {
            Self::Leaf(panel) => slots.0[panel.index()] = Some(rect),
            Self::Split {
                edge,
                preferred,
                attached,
                rest,
            } => {
                let axis = edge.axis();
                let usable = rect.extent(axis) - DIVIDER;
                let min = attached.minimum(axis, split_files);
                let max = usable - rest.minimum(axis, split_files);
                let size = preferred.clamp(min, max.max(min));
                let a = rect.with_extent(axis, size);
                let b = rect.with_extent(axis, usable - size);
                if edge.leading() {
                    attached.measure(a, split_files, slots);
                    rest.measure(b.advance(axis, size + DIVIDER), split_files, slots);
                } else {
                    rest.measure(b, split_files, slots);
                    attached.measure(a.advance(axis, usable - size + DIVIDER), split_files, slots);
                }
            }
        }
    }

    fn dock_split(&self, dock: Dock, rect: Rect, split_files: bool) -> Option<(Edge, f32)> {
        let Self::Split {
            edge,
            preferred,
            attached,
            rest,
        } = self
        else {
            return None;
        };
        let axis = edge.axis();
        let usable = rect.extent(axis) - DIVIDER;
        let min = attached.minimum(axis, split_files);
        let max = usable - rest.minimum(axis, split_files);
        let size = preferred.clamp(min, max.max(min));
        if matches!(attached.as_ref(), Self::Leaf(Panel::Dock(found)) if *found == dock) {
            return Some((*edge, max));
        }
        if matches!(rest.as_ref(), Self::Leaf(Panel::Dock(found)) if *found == dock) {
            return Some((edge.opposite(), usable - min));
        }
        let a = rect.with_extent(axis, size);
        let b = rect.with_extent(axis, usable - size);
        let (attached_rect, rest_rect) = if edge.leading() {
            (a, b.advance(axis, size + DIVIDER))
        } else {
            (a.advance(axis, usable - size + DIVIDER), b)
        };
        attached
            .dock_split(dock, attached_rect, split_files)
            .or_else(|| rest.dock_split(dock, rest_rect, split_files))
    }

    fn resize_dock(&mut self, dock: Dock, size: f32, rect: Rect, split_files: bool) -> bool {
        match self {
            Self::Split {
                edge,
                attached,
                preferred,
                rest,
            } => {
                let axis = edge.axis();
                let usable = rect.extent(axis) - DIVIDER;
                let min = attached.minimum(axis, split_files);
                let max = usable - rest.minimum(axis, split_files);
                let actual = preferred.clamp(min, max.max(min));
                if matches!(attached.as_ref(), Self::Leaf(Panel::Dock(found)) if *found == dock) {
                    *preferred = size;
                    true
                } else if matches!(rest.as_ref(), Self::Leaf(Panel::Dock(found)) if *found == dock)
                {
                    *preferred = usable - size;
                    true
                } else {
                    let a = rect.with_extent(axis, actual);
                    let b = rect.with_extent(axis, usable - actual);
                    let (a, b) = if edge.leading() {
                        (a, b.advance(axis, actual + DIVIDER))
                    } else {
                        (a.advance(axis, usable - actual + DIVIDER), b)
                    };
                    attached.resize_dock(dock, size, a, split_files)
                        || rest.resize_dock(dock, size, b, split_files)
                }
            }
            Self::Leaf(_) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockResizer {
    pub edge: Edge,
    pub divider: Rect,
    pub size: f32,
    pub min: f32,
    pub max: f32,
}

impl DockResizer {
    pub fn axis(self) -> Axis {
        self.edge.axis()
    }
    pub fn sign(self) -> f32 {
        if self.edge.leading() { 1. } else { -1. }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Layout(Node);

impl Layout {
    pub(crate) fn valid(&self) -> bool {
        self.0.validated_leaves(0, 2) == Some(0b111)
    }

    pub fn sides(places: f32, details: f32) -> Self {
        Self(Node::join(
            Node::join(
                Node::Leaf(Panel::Files),
                Node::Leaf(Panel::Dock(Dock::Details)),
                Edge::Right,
                details,
            ),
            Node::Leaf(Panel::Dock(Dock::Places)),
            Edge::Left,
            places,
        ))
    }

    pub fn geometry(&self, area: Rect, split_files: bool) -> Option<Geometry> {
        if !area.valid()
            || [Axis::Across, Axis::Down]
                .into_iter()
                .any(|axis| area.extent(axis) < self.0.minimum(axis, split_files))
        {
            return None;
        }
        let mut out = Geometry([None; 4]);
        self.0.measure(area, split_files, &mut out);
        Some(out)
    }

    /// Paint-only projection. Remove manually hidden leaves from a temporary
    /// tree and collapse their now-vacant splits. The stored layout and its
    /// preferences stay complete; the resulting geometry does not authorize
    /// dragging or resizing a projected custom dock.
    pub fn geometry_masked(
        &self,
        area: Rect,
        split_files: bool,
        visibility: DockVisibility,
    ) -> Option<Geometry> {
        if visibility.is_all() {
            return self.geometry(area, split_files);
        }
        if !area.valid() || !self.valid() {
            return None;
        }
        let mut visible = self.0.clone();
        for dock in Dock::ALL {
            if !visibility.requested(dock) {
                visible = visible.detach(Panel::Dock(dock))?;
            }
        }
        Self(visible).geometry(area, split_files)
    }

    pub fn dock_resizer(&self, dock: Dock, area: Rect, split_files: bool) -> Option<DockResizer> {
        let geometry = self.geometry(area, split_files)?;
        let dock_rect = geometry.panel(Panel::Dock(dock))?;
        let (edge, max) = self.0.dock_split(dock, area, split_files)?;
        let divider = match edge {
            Edge::Left => Rect {
                x: dock_rect.x + dock_rect.width,
                y: dock_rect.y,
                width: DIVIDER,
                height: dock_rect.height,
            },
            Edge::Right => Rect {
                x: dock_rect.x - DIVIDER,
                y: dock_rect.y,
                width: DIVIDER,
                height: dock_rect.height,
            },
            Edge::Top => Rect {
                x: dock_rect.x,
                y: dock_rect.y + dock_rect.height,
                width: dock_rect.width,
                height: DIVIDER,
            },
            Edge::Bottom => Rect {
                x: dock_rect.x,
                y: dock_rect.y - DIVIDER,
                width: dock_rect.width,
                height: DIVIDER,
            },
        };
        Some(DockResizer {
            edge,
            divider,
            size: dock_rect.extent(edge.axis()),
            min: match edge.axis() {
                Axis::Across => dock.min(),
                Axis::Down => 100.,
            },
            max,
        })
    }

    pub fn resize_dock(&mut self, dock: Dock, size: f32, area: Rect, split_files: bool) {
        if size.is_finite() && self.geometry(area, split_files).is_some() {
            self.0.resize_dock(dock, size, area, split_files);
        }
    }

    pub fn plan(
        &self,
        moving: Dock,
        source: Rect,
        area: Rect,
        split_files: bool,
    ) -> Option<DragPlan> {
        if !source.valid() || source.width <= 0. || source.height <= 0. {
            return None;
        }
        let moving = Panel::Dock(moving);
        let vacant = Self(self.0.clone().detach(moving)?);
        let geometry = vacant.geometry(area, split_files)?;
        Some(DragPlan {
            vacant,
            geometry,
            moving,
            source,
            area,
            split_files,
        })
    }
}

/// Dormant four-leaf projection. Legacy `Layout` and profile validation still
/// require exactly Files, Places, and Details; constructing this never saves it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TreeLayout(Node);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TreeVisibility {
    #[default]
    Hidden,
    Visible,
}

impl TreeLayout {
    /// The caller chooses a Tree width and which side of Places it occupies.
    /// No live dock behavior or default placement is inferred here.
    pub fn beside_places(legacy: &Layout, edge: Edge, preferred: f32) -> Option<Self> {
        if !legacy.valid()
            || !matches!(edge, Edge::Left | Edge::Right)
            || !preferred.is_finite()
            || preferred <= 0.
        {
            return None;
        }
        let tree = Self(legacy.0.clone().insert(
            Panel::Dock(Dock::Places),
            Panel::Tree,
            edge,
            preferred,
        ));
        tree.valid().then_some(tree)
    }

    pub(crate) fn valid(&self) -> bool {
        self.0.validated_leaves(0, 3) == Some(0b1111)
    }

    /// Hidden Tree removes only its leaf; the stored legacy layout remains
    /// intact. Places and Details retain independent visibility.
    pub fn geometry_masked(
        &self,
        area: Rect,
        split_files: bool,
        docks: DockVisibility,
        tree: TreeVisibility,
    ) -> Option<Geometry> {
        if !self.valid() {
            return None;
        }
        let mut visible = self.0.clone();
        if tree == TreeVisibility::Hidden {
            visible = visible.detach(Panel::Tree)?;
        }
        for dock in Dock::ALL {
            if !docks.requested(dock) {
                visible = visible.detach(Panel::Dock(dock))?;
            }
        }
        Layout(visible).geometry(area, split_files)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry([Option<Rect>; 4]);

impl Geometry {
    pub fn panel(self, panel: Panel) -> Option<Rect> {
        self.0[panel.index()]
    }
}

pub struct DragPlan {
    vacant: Layout,
    pub geometry: Geometry,
    moving: Panel,
    source: Rect,
    area: Rect,
    split_files: bool,
}

#[derive(Debug)]
pub struct Candidate {
    pub layout: Layout,
    pub geometry: Geometry,
    pub target: Target,
    pub edge: Edge,
}

impl DragPlan {
    pub fn candidate(&self, target: Target, edge: Edge) -> Option<Candidate> {
        let rect = match target {
            Target::Workspace => self.area,
            Target::Panel(panel) => self.geometry.panel(panel)?,
        };
        // Keep the lifted size on the new axis unless it would swallow the target.
        let preferred = self
            .source
            .width
            .min(self.source.height)
            .min((rect.extent(edge.axis()) - DIVIDER).max(0.) * 0.68);
        let layout = Layout(match target {
            Target::Workspace => Node::join(
                self.vacant.0.clone(),
                Node::Leaf(self.moving),
                edge,
                preferred,
            ),
            Target::Panel(panel) => {
                self.vacant
                    .0
                    .clone()
                    .insert(panel, self.moving, edge, preferred)
            }
        });
        let geometry = layout.geometry(self.area, self.split_files)?;
        Some(Candidate {
            layout,
            geometry,
            target,
            edge,
        })
    }

    pub fn at(&self, x: f32, y: f32, allow_nesting: bool) -> Option<Candidate> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let outer = self.area.distances(x, y);
        if outer.iter().any(|d| *d < 0.) {
            return None;
        }
        let nearest = |distances: [f32; 4]| {
            let (index, value) = distances
                .into_iter()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .expect("four edges");
            (Edge::ALL[index], value)
        };
        let (edge, distance) = nearest(outer);
        if distance <= 18. {
            return self.candidate(Target::Workspace, edge);
        }
        if !allow_nesting {
            return None;
        }
        for panel in Panel::ALL {
            let Some(rect) = self.geometry.panel(panel) else {
                continue;
            };
            let d = rect.distances(x, y);
            if d.iter().any(|d| *d < 0.) {
                continue;
            }
            let (edge, value) = nearest([
                d[0] / rect.width,
                d[1] / rect.width,
                d[2] / rect.height,
                d[3] / rect.height,
            ]);
            if value <= 0.32 {
                return self.candidate(Target::Panel(panel), edge);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACES: Panel = Panel::Dock(Dock::Places);
    const DETAILS: Panel = Panel::Dock(Dock::Details);

    fn nested_right() -> Layout {
        // The two docks share an outer right stack, and Places is above Details.
        Layout(Node::join(
            Node::Leaf(Panel::Files),
            Node::join(Node::Leaf(DETAILS), Node::Leaf(PLACES), Edge::Top, 172.),
            Edge::Right,
            228.,
        ))
    }

    #[test]
    fn hidden_tree_preserves_legacy_bytes_geometry_and_independent_dock_masks() {
        let area = Rect {
            x: 17., y: 23., width: 1440., height: 820.,
        };
        let masks = [
            DockVisibility::ALL,
            DockVisibility::NONE,
            DockVisibility::ALL.with(Dock::Places, false),
            DockVisibility::ALL.with(Dock::Details, false),
        ];
        for legacy in [Layout::sides(190., 220.), nested_right()] {
            let raw = serde_json::to_vec(&legacy).unwrap();
            assert!(legacy.valid());
            for edge in [Edge::Left, Edge::Right] {
                let tree = TreeLayout::beside_places(&legacy, edge, 180.).unwrap();
                assert!(tree.valid());
                assert!(!Layout(tree.0.clone()).valid());
                let future_bytes = serde_json::to_vec(&tree).unwrap();
                let parsed: TreeLayout = serde_json::from_slice(&future_bytes).unwrap();
                assert!(parsed.valid());
                assert_eq!(parsed, tree);
                for split in [false, true] {
                    for docks in masks {
                        assert_eq!(
                            tree.geometry_masked(area, split, docks, TreeVisibility::default()),
                            legacy.geometry_masked(area, split, docks)
                        );
                        assert_eq!(
                            tree.geometry_masked(area, split, docks, TreeVisibility::Hidden)
                                .unwrap()
                                .panel(Panel::Tree),
                            None
                        );
                    }
                }
            }
            assert_eq!(serde_json::to_vec(&legacy).unwrap(), raw);
        }
    }

    #[test]
    fn visible_tree_is_a_fourth_nonoverlapping_leaf_and_never_forces_a_narrow_legacy_layout() {
        let legacy = Layout::sides(190., 220.);
        let tree = TreeLayout::beside_places(&legacy, Edge::Left, 180.).unwrap();
        let area = Rect::workspace(1440., 820.);
        let panels = [Panel::Files, PLACES, DETAILS, Panel::Tree];
        for split in [false, true] {
            for docks in [
                DockVisibility::ALL,
                DockVisibility::ALL.with(Dock::Places, false),
                DockVisibility::ALL.with(Dock::Details, false),
                DockVisibility::NONE,
            ] {
                let geometry = tree
                    .geometry_masked(area, split, docks, TreeVisibility::Visible)
                    .unwrap();
                assert!(geometry.panel(Panel::Files).is_some());
                assert!(geometry.panel(Panel::Tree).is_some());
                for dock in Dock::ALL {
                    assert_eq!(geometry.panel(Panel::Dock(dock)).is_some(), docks.requested(dock));
                }
                let rectangles: Vec<_> = panels
                    .into_iter()
                    .filter_map(|panel| geometry.panel(panel))
                    .collect();
                for (i, a) in rectangles.iter().enumerate() {
                    assert!(a.x >= area.x && a.y >= area.y);
                    assert!(a.width > 0. && a.height > 0.);
                    assert!(a.x + a.width <= area.x + area.width);
                    assert!(a.y + a.height <= area.y + area.height);
                    for b in rectangles.iter().skip(i + 1) {
                        assert!(
                            a.x + a.width <= b.x
                                || b.x + b.width <= a.x
                                || a.y + a.height <= b.y
                                || b.y + b.height <= a.y
                        );
                    }
                }
            }
        }
        let narrow = Rect::workspace(770., 590.);
        assert!(legacy.geometry(narrow, false).is_some());
        assert_eq!(
            tree.geometry_masked(narrow, false, DockVisibility::ALL, TreeVisibility::Hidden),
            legacy.geometry(narrow, false)
        );
        assert_eq!(
            tree.geometry_masked(narrow, false, DockVisibility::ALL, TreeVisibility::Visible),
            None
        );
    }

    #[test]
    fn tree_attachment_requires_a_valid_legacy_layout_and_explicit_horizontal_size() {
        let legacy = Layout::sides(190., 220.);
        for edge in [Edge::Top, Edge::Bottom] {
            assert!(TreeLayout::beside_places(&legacy, edge, 180.).is_none());
        }
        for size in [0., -1., f32::NAN, f32::INFINITY] {
            assert!(TreeLayout::beside_places(&legacy, Edge::Left, size).is_none());
        }
        assert!(TreeLayout::beside_places(&Layout(Node::Leaf(Panel::Files)), Edge::Left, 180.).is_none());
    }

    #[test]
    fn hiding_nested_docks_collapses_only_the_vacant_splits_and_keeps_saved_placement() {
        let saved = nested_right();
        let stored = serde_json::to_vec(&saved).unwrap();
        let area = Rect {
            x: 17.,
            y: 23.,
            width: 1100.,
            height: 650.,
        };
        for split in [false, true] {
            let all = saved.geometry(area, split).unwrap();
            assert_eq!(
                saved.geometry_masked(area, split, DockVisibility::ALL),
                Some(all.clone())
            );
            let right_rect = Rect {
                x: 889.,
                y: 23.,
                width: 228.,
                height: 650.,
            };
            let files = Rect {
                x: 17.,
                y: 23.,
                width: 864.,
                height: 650.,
            };
            for (hidden, still_visible) in [(Dock::Places, DETAILS), (Dock::Details, PLACES)] {
                let requested = DockVisibility::ALL.with(hidden, false);
                let fitted = saved.geometry_masked(area, split, requested).unwrap();
                assert_eq!(fitted.panel(Panel::Dock(hidden)), None);
                assert_eq!(fitted.panel(still_visible), Some(right_rect));
                assert_eq!(fitted.panel(Panel::Files), Some(files));
                assert_eq!(
                    saved.geometry_masked(area, split, requested.with(hidden, true)),
                    Some(all.clone()),
                );
            }
            let no_docks = saved
                .geometry_masked(area, split, DockVisibility::NONE)
                .unwrap();
            assert_eq!(no_docks.panel(Panel::Files), Some(area));
            assert_eq!(no_docks.panel(PLACES), None);
            assert_eq!(no_docks.panel(DETAILS), None);
            assert_eq!(serde_json::to_vec(&saved).unwrap(), stored);
            assert!(saved.valid());
        }
    }

    #[test]
    fn masked_placement_can_fit_a_tighter_frame_without_lying_about_hidden_docks() {
        let layout = Layout::sides(195., 240.);
        let details_only = DockVisibility::ALL.with(Dock::Places, false);
        for split in [false, true] {
            let narrow = Rect::workspace(690., 590.);
            assert!(
                layout
                    .geometry_masked(narrow, split, DockVisibility::ALL)
                    .is_none()
            );
            let projected = layout.geometry_masked(narrow, split, details_only).unwrap();
            assert_eq!(projected.panel(PLACES), None);
            let details = projected.panel(DETAILS).unwrap();
            let files = projected.panel(Panel::Files).unwrap();
            assert!(details.width >= Dock::Details.min());
            assert_eq!(files.width + DIVIDER + details.width, narrow.width);
            assert_eq!(details.x + details.width, narrow.width);
            let too_tight = Rect::workspace(550., 590.);
            assert!(details_only.requested(Dock::Details));
            assert!(
                layout
                    .geometry_masked(too_tight, split, details_only)
                    .is_none()
            );
            assert_eq!(
                layout.geometry_masked(Rect::workspace(1200., 590.), split, DockVisibility::ALL),
                layout.geometry(Rect::workspace(1200., 590.), split),
            );

            let nested = nested_right();
            let short = Rect::workspace(1100., 194.);
            assert!(
                nested
                    .geometry_masked(short, split, DockVisibility::ALL)
                    .is_none()
            );
            let projected = nested.geometry_masked(short, split, details_only).unwrap();
            assert_eq!(projected.panel(DETAILS).unwrap().height, short.height);
            assert_eq!(projected.panel(PLACES), None);
        }
    }

    #[test]
    fn invalid_viewports_are_not_projected_even_with_no_docks() {
        let layout = nested_right();
        for bad in [
            Rect::workspace(-1., 600.),
            Rect::workspace(1200., f32::NAN),
            Rect::workspace(f32::INFINITY, 600.),
            Rect {
                x: f32::NAN,
                ..Rect::workspace(1200., 600.)
            },
        ] {
            for mask in [
                DockVisibility::ALL,
                DockVisibility::NONE,
                DockVisibility::ALL.with(Dock::Details, false),
            ] {
                for split in [false, true] {
                    assert_eq!(layout.geometry_masked(bad, split, mask), None);
                }
            }
        }
    }

    #[test]
    fn source_is_removed_and_reinserted_only_once_using_its_measured_width() {
        let layout = Layout::sides(200., 225.);
        let area = Rect::workspace(1200., 800.);
        let source = layout.geometry(area, true).unwrap().panel(PLACES).unwrap();
        let plan = layout.plan(Dock::Places, source, area, true).unwrap();
        assert_eq!(plan.geometry.panel(PLACES), None);
        assert!(plan.candidate(Target::Panel(PLACES), Edge::Right).is_none());
        let candidate = plan.at(1199., 400., false).unwrap();
        let places = candidate.geometry.panel(PLACES).unwrap();
        assert_eq!((places.x, places.width), (1000., 200.));
        assert_eq!(
            candidate.layout.geometry(area, true),
            Some(candidate.geometry)
        );
        assert_eq!(
            layout.geometry(area, true).unwrap().panel(PLACES),
            Some(source)
        );
    }

    #[test]
    fn nested_split_only_changes_the_target_region_and_respects_center_budget() {
        let layout = Layout::sides(200., 225.);
        let area = Rect::workspace(1200., 800.);
        let source = layout.geometry(area, false).unwrap().panel(PLACES).unwrap();
        let plan = layout.plan(Dock::Places, source, area, false).unwrap();
        let nested = plan.candidate(Target::Panel(DETAILS), Edge::Top).unwrap();
        assert_eq!(
            nested.geometry.panel(Panel::Files),
            plan.geometry.panel(Panel::Files)
        );
        let first = nested.geometry.panel(PLACES).unwrap();
        let second = nested.geometry.panel(DETAILS).unwrap();
        assert_eq!((first.x, first.width), (second.x, second.width));
        assert_eq!(first.y + first.height + DIVIDER, second.y);
        assert!(second.height > 100.);
        assert_eq!(second.y + second.height, area.height);
    }

    #[test]
    fn outside_and_infeasible_targets_do_not_commit() {
        let layout = Layout::sides(200., 225.);
        let area = Rect::workspace(800., 230.);
        let source = Rect::workspace(200., 230.);
        let plan = layout.plan(Dock::Places, source, area, true).unwrap();
        assert!(plan.at(-1., 115., true).is_none());
        assert!(plan.at(400., 1., false).is_none()); // Too short for a top dock.
        assert!(plan.at(799., 100., false).is_some());
        assert!(plan.at(f32::NAN, 10., true).is_none());
    }

    #[test]
    fn placed_docks_keep_independent_resizers_after_nesting() {
        let area = Rect::workspace(1200., 800.);
        let original = Layout::sides(200., 225.);
        let source = original
            .geometry(area, false)
            .unwrap()
            .panel(PLACES)
            .unwrap();
        let mut layout = original
            .plan(Dock::Places, source, area, false)
            .unwrap()
            .candidate(Target::Panel(DETAILS), Edge::Top)
            .unwrap()
            .layout;
        let places = layout.dock_resizer(Dock::Places, area, false).unwrap();
        let details = layout.dock_resizer(Dock::Details, area, false).unwrap();
        assert_eq!(places.axis(), Axis::Down);
        assert_eq!(details.axis(), Axis::Down);
        assert_eq!(places.divider.y, places.size);
        let before = layout.geometry(area, false).unwrap();
        layout.resize_dock(Dock::Places, 260., area, false);
        let after = layout.geometry(area, false).unwrap();
        assert_eq!(after.panel(PLACES).unwrap().height, 260.);
        assert_eq!(after.panel(Panel::Files), before.panel(Panel::Files));
        assert_eq!(
            after.panel(DETAILS).unwrap().width,
            before.panel(DETAILS).unwrap().width
        );
        assert_eq!(
            layout
                .dock_resizer(Dock::Places, area, false)
                .unwrap()
                .divider
                .y,
            260.
        );
    }
}
