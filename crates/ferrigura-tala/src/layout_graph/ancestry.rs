// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{layout,node,topology_preflight}.go.

#[cfg(test)]
use std::convert::Infallible;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Vessel<Node> {
    pub node: Option<Node>,
}

/// Effective ancestry extends authored containers with the grouping vessels
/// that temporarily own nodes during layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Ownership<Node> {
    pub container: Option<Node>,
    pub cluster: Option<Vessel<Node>>,
    pub sequence: Option<Vessel<Node>>,
}

impl<Node: Copy> Ownership<Node> {
    pub(super) const fn contained(container: Option<Node>) -> Self {
        Self {
            container,
            cluster: None,
            sequence: None,
        }
    }

    fn parent(self) -> Option<Node> {
        self.container.or_else(|| {
            self.cluster
                .or(self.sequence)
                .and_then(|vessel| vessel.node)
        })
    }
}

#[cfg(test)]
pub(super) fn is_descendant_of<Node: Copy + Eq>(
    node: Option<Node>,
    ancestor: Option<Node>,
    ownership: impl FnMut(Node) -> Ownership<Node>,
) -> bool {
    let result = guarded_descendant_of(node, ancestor, ownership, |_| Ok::<_, Infallible>(()));
    match result {
        Ok(result) => result,
        Err(never) => match never {},
    }
}

/// Charges the starting node and every visited parent, including the root
/// marker if the walk reaches it. The caller owns the operation's budget.
pub(super) fn guarded_descendant_of<Node: Copy + Eq, Failure>(
    mut node: Option<Node>,
    ancestor: Option<Node>,
    mut ownership: impl FnMut(Node) -> Ownership<Node>,
    mut step: impl FnMut(Option<Node>) -> Result<(), Failure>,
) -> Result<bool, Failure> {
    loop {
        step(node)?;
        if node == ancestor {
            return Ok(true);
        }
        let Some(current) = node else {
            return Ok(false);
        };
        node = ownership(current).parent();
    }
}

#[cfg(test)]
mod tests;
