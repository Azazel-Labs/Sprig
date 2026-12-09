//! Finding the SVG roots a node draws in.

use super::*;

/// The outermost `svg` that `node` is or is in, whose box draws it.
pub(crate) fn svg_root(tree: &Tree, atoms: &Atoms, node: NodeId) -> Option<NodeId> {
    let svg = atoms.svg()?;
    outermost_svg(tree, svg, node)
}

pub(crate) fn outermost_svg(tree: &Tree, svg: Atom, node: NodeId) -> Option<NodeId> {
    std::iter::once(node)
        .chain(tree.ancestors(node))
        .filter(|&n| tree.element(n).is_some_and(|e| e.tag == svg))
        .last()
}

/// Adds to `out` [`svg_root`] of each of `nodes`. Nodes in document order (as a restyle lists them) cost one step
/// each: `path` keeps the last node's ancestors, each with its svg root.
pub(crate) fn svg_roots(
    tree: &Tree,
    svg: Atom,
    nodes: &[NodeId],
    path: &mut Vec<(NodeId, Option<NodeId>)>,
    out: &mut Vec<NodeId>,
) {
    path.clear();
    for &n in nodes {
        let is_svg = tree.element(n).is_some_and(|e| e.tag == svg);
        let root = match tree.get(n).and_then(|node| node.parent()) {
            Some(parent) => {
                while path.last().is_some_and(|&(p, _)| p != parent) {
                    path.pop();
                }
                let above = match path.last() {
                    Some(&(_, r)) => r,
                    None => {
                        let r = outermost_svg(tree, svg, parent);
                        path.push((parent, r));
                        r
                    }
                };
                above.or(is_svg.then_some(n))
            }
            None => {
                path.clear();
                is_svg.then_some(n)
            }
        };
        path.push((n, root));
        out.extend(root);
    }
}
