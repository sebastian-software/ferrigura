// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/graph.go.

pub(super) fn reverse_container_order<Node, Children, Members>(
    root: Option<Node>,
    mut children: impl FnMut(Option<Node>) -> Children,
    mut cluster_members: impl FnMut(Node) -> Members,
    mut is_container: impl FnMut(Node) -> bool,
) -> Vec<Node>
where
    Node: Copy,
    Children: IntoIterator<Item = Node>,
    Members: IntoIterator<Item = Node>,
{
    enum Visit<Node> {
        Child(Node),
        ClusterMember(Node),
        Emit(Node),
    }

    if root.is_some_and(|node| !is_container(node)) {
        return Vec::new();
    }
    let mut stack = children(root)
        .into_iter()
        .map(Visit::Child)
        .collect::<Vec<_>>();
    let mut order = Vec::new();
    while let Some(visit) = stack.pop() {
        match visit {
            Visit::Child(node) | Visit::ClusterMember(node) if is_container(node) => {
                stack.push(Visit::Emit(node));
                stack.extend(children(Some(node)).into_iter().map(Visit::Child));
            }
            Visit::Child(node) => {
                stack.extend(cluster_members(node).into_iter().map(Visit::ClusterMember));
            }
            Visit::Emit(node) => order.push(node),
            Visit::ClusterMember(_) => {}
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::reverse_container_order;

    #[test]
    fn graph_reverse_depth_first_order_prefers_container_children_for_dual_role_vessel() {
        let children = |root| match root {
            None => &[1, 11][..],
            Some(1) => &[2, 3],
            Some(2) => &[4],
            Some(3) => &[5],
            Some(4) => &[6],
            Some(5) => &[7, 9],
            Some(6) => &[8],
            Some(9) => &[10],
            Some(11) => &[12, 13],
            Some(12) => &[14],
            Some(13) => &[15],
            Some(14) => &[16],
            Some(15) => &[17, 19],
            Some(16) => &[18],
            Some(19) => &[20],
            _ => &[],
        };
        let cluster = |node| -> &[usize] {
            if node == 11 {
                &[12, 13, 14, 15, 16, 17, 18, 19, 20]
            } else {
                &[]
            }
        };
        let order = reverse_container_order(
            None,
            |root| children(root).iter().copied(),
            |node| cluster(node).iter().copied(),
            |node| !children(Some(node)).is_empty(),
        );
        assert_eq!(order, [19, 15, 13, 16, 14, 12, 11, 9, 5, 3, 6, 4, 2, 1]);
    }
}
