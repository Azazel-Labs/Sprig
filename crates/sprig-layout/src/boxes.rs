//! The box tree taffy lays out: flat arrays that a rebuild clears and fills again, with every node's children in
//! one shared list, so building and laying out allocate only while the arrays grow.

use taffy::{
    AvailableSpace, BlockContext, Cache, CacheTree, DetailedGridInfo, DetailedLayoutInfo, Layout, LayoutBlockContainer,
    LayoutContainingBlock, LayoutFlexboxContainer, LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree,
    NodeId, RunMode, Size, Style, TraversePartialTree, TraverseTree,
};

use crate::Kind;

struct Node {
    style: Style,
    kind: Kind,
    parent: Option<NodeId>,
    /// Its children: `len` of them from `at` in [`Boxes::kids`], with room for `room`.
    at: u32,
    len: u32,
    room: u32,
    cache: Cache,
    layout: Layout,
    /// Out-of-flow boxes it's the containing block of.
    hoisted: Vec<NodeId>,
    detailed: DetailedLayoutInfo,
    /// What a leaf was asked since it was last marked dirty, and what it answered: everything laid out since
    /// was laid out from these answers. Kept for up to [`ASKED`] different questions; past that, `full` is set.
    asked: Vec<(LayoutInput, LayoutOutput)>,
    full: bool,
    /// The widths it was given since what it measured was last dropped.
    widths: Widths,
}

/// The widths a box was laid out at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Widths {
    #[default]
    None,
    /// Always this one.
    One(f32),
    /// Different ones, or one of its own choosing.
    Many,
}

impl Widths {
    fn see(&mut self, width: Option<f32>) {
        *self = match (*self, width) {
            (Widths::None, Some(w)) => Widths::One(w),
            (Widths::One(v), Some(w)) if v == w => Widths::One(v),
            _ => Widths::Many,
        };
    }
}

/// How many different questions a leaf's answers are kept for.
const ASKED: usize = 8;

/// The tree of boxes for taffy, by index.
#[derive(Default)]
pub(crate) struct Boxes {
    nodes: Vec<Node>,
    kids: Vec<NodeId>,
    /// Nodes cleared away whose hoisted lists are kept to fill again.
    spare: Vec<Node>,
}

fn index(n: NodeId) -> usize {
    usize::from(n)
}

impl Boxes {
    /// Forgets every node, keeping the memory.
    pub(crate) fn clear(&mut self) {
        // Keep the nodes whose lists have memory; the rest drop their styles now.
        self.spare.extend(self.nodes.drain(..).filter(|n| {
            n.hoisted.capacity() > 0 || n.asked.capacity() > 0 || matches!(n.detailed, DetailedLayoutInfo::Grid(_))
        }));
        self.kids.clear();
    }

    /// A new node without children.
    pub(crate) fn leaf(&mut self, style: Style, kind: Kind) -> NodeId {
        let id = NodeId::from(self.nodes.len());
        let node = match self.spare.pop() {
            Some(mut n) => {
                n.style = style;
                n.kind = kind;
                n.parent = None;
                (n.at, n.len, n.room) = (0, 0, 0);
                n.cache.clear();
                n.layout = Layout::new();
                n.hoisted.clear();
                n.asked.clear();
                n.full = false;
                n.widths = Widths::None;
                n
            }
            None => Node {
                style,
                kind,
                parent: None,
                at: 0,
                len: 0,
                room: 0,
                cache: Cache::new(),
                layout: Layout::new(),
                hoisted: Vec::new(),
                detailed: DetailedLayoutInfo::None,
                asked: Vec::new(),
                full: false,
                widths: Widths::None,
            },
        };
        self.nodes.push(node);
        id
    }

    /// A new node with `children`.
    pub(crate) fn node(&mut self, style: Style, kind: Kind, children: &[NodeId]) -> NodeId {
        let id = self.leaf(style, kind);
        self.set_children(id, children);
        id
    }

    /// Sets `parent`'s children, in place when they fit where its old ones were.
    pub(crate) fn set_children(&mut self, parent: NodeId, children: &[NodeId]) {
        let node = &self.nodes[index(parent)];
        for i in node.at..node.at + node.len {
            let c = self.kids[i as usize];
            self.nodes[index(c)].parent = None;
        }
        let len = children.len() as u32;
        let node = &self.nodes[index(parent)];
        let at = if len <= node.room {
            node.at
        } else {
            let at = self.kids.len() as u32;
            self.kids.resize(self.kids.len() + children.len(), NodeId::from(0usize));
            self.nodes[index(parent)].room = len;
            at
        };
        self.kids[at as usize..(at + len) as usize].copy_from_slice(children);
        let node = &mut self.nodes[index(parent)];
        (node.at, node.len) = (at, len);
        for &c in children {
            self.nodes[index(c)].parent = Some(parent);
        }
        self.mark_dirty(parent);
    }

    pub(crate) fn kids_of(&self, n: NodeId) -> &[NodeId] {
        let node = &self.nodes[index(n)];
        &self.kids[node.at as usize..(node.at + node.len) as usize]
    }

    pub(crate) fn set_style(&mut self, n: NodeId, style: Style) {
        self.nodes[index(n)].style = style;
        self.mark_dirty(n);
    }

    pub(crate) fn kind(&self, n: NodeId) -> Kind {
        self.nodes[index(n)].kind
    }

    pub(crate) fn style(&self, n: NodeId) -> &Style {
        &self.nodes[index(n)].style
    }

    pub(crate) fn parent(&self, n: NodeId) -> Option<NodeId> {
        self.nodes[index(n)].parent
    }

    pub(crate) fn detailed(&self, n: NodeId) -> &DetailedLayoutInfo {
        &self.nodes[index(n)].detailed
    }

    /// The width `n` was always given since what it measured was last dropped, if it was given one width and
    /// never left to choose its own.
    pub(crate) fn given_width(&self, n: NodeId) -> Option<f32> {
        match self.nodes[index(n)].widths {
            Widths::One(w) => Some(w),
            _ => None,
        }
    }

    /// What leaf `n` was asked since it was last marked dirty, with its answers; `None` when that's more than
    /// it keeps.
    pub(crate) fn asked(&self, n: NodeId) -> Option<&[(LayoutInput, LayoutOutput)]> {
        let node = &self.nodes[index(n)];
        (!node.full).then_some(&node.asked[..])
    }

    /// Takes leaf `n`'s new answers to what it was asked, in order, where they leave every box laid out from
    /// the old ones as it is: the boxes holding it keep what they measured, and it measures afresh when next
    /// asked.
    pub(crate) fn answered(&mut self, n: NodeId, answers: &mut Vec<LayoutOutput>) {
        let node = &mut self.nodes[index(n)];
        for (asked, answer) in node.asked.iter_mut().zip(answers.drain(..)) {
            asked.1 = answer;
        }
        node.cache.clear();
    }

    pub(crate) fn layout(&self, n: NodeId) -> &Layout {
        &self.nodes[index(n)].layout
    }

    /// Drops what was measured of `n` and the boxes holding it.
    pub(crate) fn mark_dirty(&mut self, n: NodeId) {
        // Boxes already emptied have had their ancestors emptied too, but for a leaf that took new answers (see
        // [`Boxes::answered`]): its own box may be empty when the boxes holding it aren't.
        let mut next = Some(n);
        let mut first = true;
        while let Some(n) = next {
            let node = &mut self.nodes[index(n)];
            node.asked.clear();
            node.full = false;
            node.widths = Widths::None;
            if matches!(node.cache.clear(), taffy::ClearState::AlreadyEmpty) && !first {
                break;
            }
            first = false;
            next = node.parent;
        }
    }

    /// Lays out the tree under `root` in `avail`, measuring leaves with `measure`.
    pub(crate) fn compute<M>(&mut self, root: NodeId, avail: Size<AvailableSpace>, measure: M)
    where
        M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
    {
        let mut view = View { boxes: self, measure };
        taffy::compute_root_layout(&mut view, root, avail);
    }
}

/// The tree with the measure function, as taffy sees it.
struct View<'a, M> {
    boxes: &'a mut Boxes,
    measure: M,
}

impl<M> View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    fn node(&self, n: NodeId) -> &Node {
        &self.boxes.nodes[index(n)]
    }

    fn child_layout(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return taffy::compute_hidden_layout(self, n);
        }
        taffy::compute_cached_layout(self, n, inputs, |tree, n, inputs| {
            tree.boxes.nodes[index(n)].widths.see(inputs.known_dimensions.width);
            let node = tree.node(n);
            let mut output = match (node.style.display, node.len > 0) {
                (taffy::Display::None, _) => taffy::compute_hidden_layout(tree, n),
                (taffy::Display::Block, true) => taffy::compute_block_layout(tree, n, inputs, block_ctx),
                (taffy::Display::FlowRoot, true) => taffy::compute_block_layout(tree, n, inputs, None),
                (taffy::Display::Flex, true) => taffy::compute_flexbox_layout(tree, n, inputs),
                (taffy::Display::Grid, true) => taffy::compute_grid_layout(tree, n, inputs),
                (_, false) => {
                    let node = &tree.boxes.nodes[index(n)];
                    let output = (tree.measure)(inputs, node.kind, &node.style);
                    let node = &mut tree.boxes.nodes[index(n)];
                    if let Some(asked) = node.asked.iter_mut().find(|a| a.0 == inputs) {
                        asked.1.clone_from(&output);
                    } else if node.asked.len() < ASKED {
                        node.asked.push((inputs, output.clone()));
                    } else {
                        node.full = true;
                    }
                    output
                }
            };
            if inputs.run_mode == RunMode::PerformLayout {
                taffy::compute_oof_layout(tree, n, &mut output);
            }
            output
        })
    }
}

impl<M> TraversePartialTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    type ChildIter<'a>
        = std::iter::Copied<std::slice::Iter<'a, NodeId>>
    where
        Self: 'a;

    fn child_ids(&self, parent: NodeId) -> Self::ChildIter<'_> {
        self.boxes.kids_of(parent).iter().copied()
    }

    fn child_count(&self, parent: NodeId) -> usize {
        self.node(parent).len as usize
    }

    fn get_child_id(&self, parent: NodeId, i: usize) -> NodeId {
        self.boxes.kids_of(parent)[i]
    }
}

impl<M> TraverseTree for View<'_, M> where M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput {}

impl<M> LayoutPartialTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type CustomIdent = String;

    fn get_core_container_style(&self, n: NodeId) -> &Style {
        &self.node(n).style
    }

    fn set_unrounded_layout(&mut self, n: NodeId, layout: &Layout) {
        self.boxes.nodes[index(n)].layout = *layout;
    }

    fn compute_child_layout(&mut self, n: NodeId, inputs: LayoutInput) -> LayoutOutput {
        self.child_layout(n, inputs, None)
    }
}

impl<M> LayoutContainingBlock for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    type OofItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_oof_item_style(&self, n: NodeId) -> &Style {
        &self.node(n).style
    }

    fn clear_hoisted_children(&mut self, n: NodeId) {
        self.boxes.nodes[index(n)].hoisted.clear();
    }

    fn add_hoisted_children(&mut self, n: NodeId, hoisted: &[NodeId]) {
        self.boxes.nodes[index(n)].hoisted.extend_from_slice(hoisted);
    }

    fn get_detailed_layout_info(&self, n: NodeId) -> &DetailedLayoutInfo {
        &self.node(n).detailed
    }
}

impl<M> CacheTree for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    fn cache_get(&self, n: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.node(n).cache.get(input)
    }

    fn cache_store(&mut self, n: NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.boxes.nodes[index(n)].cache.store(input, output);
    }

    fn cache_clear(&mut self, n: NodeId) {
        let node = &mut self.boxes.nodes[index(n)];
        node.cache.clear();
        node.widths = Widths::None;
    }
}

impl<M> LayoutBlockContainer for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    type BlockContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_block_container_style(&self, n: NodeId) -> &Style {
        &self.node(n).style
    }

    fn get_block_child_style(&self, n: NodeId) -> &Style {
        &self.node(n).style
    }

    fn compute_block_child_layout(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.child_layout(n, inputs, block_ctx)
    }
}

impl<M> LayoutFlexboxContainer for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_flexbox_container_style(&self, n: NodeId) -> &Style {
        &self.node(n).style
    }

    fn get_flexbox_child_style(&self, n: NodeId) -> &Style {
        &self.node(n).style
    }
}

impl<M> LayoutGridContainer for View<'_, M>
where
    M: FnMut(LayoutInput, Kind, &Style) -> LayoutOutput,
{
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_grid_container_style(&self, n: NodeId) -> &Style {
        &self.node(n).style
    }

    fn get_grid_child_style(&self, n: NodeId) -> &Style {
        &self.node(n).style
    }

    fn set_detailed_grid_info(&mut self, n: NodeId, info: DetailedGridInfo) {
        // Into the box it had, when it had one.
        match &mut self.boxes.nodes[index(n)].detailed {
            DetailedLayoutInfo::Grid(b) => **b = info,
            d => *d = DetailedLayoutInfo::Grid(Box::new(info)),
        }
    }
}
