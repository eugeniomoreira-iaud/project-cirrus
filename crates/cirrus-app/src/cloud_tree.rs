//! The Clouds panel's folder tree. Clouds appear by persistent ID; folders
//! only group and hide them.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FolderId(pub u64);

/// Marks a folder with no saved ID; [`CloudTree::from_roots`] numbers it.
pub const UNNUMBERED: FolderId = FolderId(u64::MAX);

#[derive(Clone, Debug, PartialEq)]
pub enum TreeNode {
    /// A persistent cloud ID.
    Cloud(u64),
    Folder(Folder),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    pub open: bool,
    pub visible: bool,
    pub children: Vec<TreeNode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeRef {
    Cloud(u64),
    Folder(FolderId),
}

/// Where a moved node lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAt {
    Before(NodeRef),
    After(NodeRef),
    /// Last child of the folder.
    Into(FolderId),
    /// Last at the top level.
    End,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloudTree {
    pub roots: Vec<TreeNode>,
    next_id: u64,
}

impl TreeNode {
    pub fn node_ref(&self) -> NodeRef {
        match self {
            TreeNode::Cloud(id) => NodeRef::Cloud(*id),
            TreeNode::Folder(folder) => NodeRef::Folder(folder.id),
        }
    }
}

impl CloudTree {
    /// A tree of `roots`: folders keep their ID, and those marked
    /// [`UNNUMBERED`] get fresh ones above every kept ID.
    pub fn from_roots(roots: Vec<TreeNode>) -> Self {
        fn highest(nodes: &[TreeNode]) -> Option<u64> {
            nodes
                .iter()
                .filter_map(|node| match node {
                    TreeNode::Folder(f) => highest(&f.children)
                        .into_iter()
                        .chain((f.id != UNNUMBERED).then_some(f.id.0))
                        .max(),
                    TreeNode::Cloud(_) => None,
                })
                .max()
        }
        fn number(nodes: &mut [TreeNode], next: &mut u64) {
            for node in nodes {
                if let TreeNode::Folder(folder) = node {
                    if folder.id == UNNUMBERED {
                        folder.id = FolderId(*next);
                        *next += 1;
                    }
                    number(&mut folder.children, next);
                }
            }
        }
        let mut tree = CloudTree {
            next_id: highest(&roots).map_or(0, |id| id + 1),
            roots,
        };
        number(&mut tree.roots, &mut tree.next_id);
        tree
    }

    /// Adds `cloud` at the end of the top level unless the tree holds it.
    pub fn insert(&mut self, cloud: u64) {
        if !contains(&self.roots, NodeRef::Cloud(cloud)) {
            self.roots.push(TreeNode::Cloud(cloud));
        }
    }

    pub fn remove_cloud(&mut self, cloud: u64) {
        take(&mut self.roots, NodeRef::Cloud(cloud));
    }

    /// Where `cloud` sits, as a drop that puts it back there: after its
    /// previous sibling, else before its next, else into its folder.
    pub fn place(&self, cloud: u64) -> DropAt {
        fn find(nodes: &[TreeNode], cloud: u64, parent: Option<FolderId>) -> Option<DropAt> {
            let me = NodeRef::Cloud(cloud);
            if let Some(index) = nodes.iter().position(|node| node.node_ref() == me) {
                let sibling =
                    |at: Option<usize>| at.and_then(|at| nodes.get(at)).map(TreeNode::node_ref);
                return Some(
                    match (sibling(index.checked_sub(1)), sibling(Some(index + 1))) {
                        (Some(previous), _) => DropAt::After(previous),
                        (None, Some(next)) => DropAt::Before(next),
                        (None, None) => parent.map_or(DropAt::End, DropAt::Into),
                    },
                );
            }
            nodes.iter().find_map(|node| match node {
                TreeNode::Folder(folder) => find(&folder.children, cloud, Some(folder.id)),
                TreeNode::Cloud(_) => None,
            })
        }
        find(&self.roots, cloud, None).unwrap_or(DropAt::End)
    }

    /// Every cloud in depth-first display order.
    pub fn order(&self) -> Vec<u64> {
        let mut clouds = Vec::new();
        collect(&self.roots, &mut clouds);
        clouds
    }

    /// Whether some folder enclosing `cloud` is hidden.
    pub fn hidden_by_folder(&self, cloud: u64) -> bool {
        fn hidden(nodes: &[TreeNode], cloud: u64, above: bool) -> Option<bool> {
            nodes.iter().find_map(|node| match node {
                TreeNode::Cloud(id) => (*id == cloud).then_some(above),
                TreeNode::Folder(folder) => {
                    hidden(&folder.children, cloud, above || !folder.visible)
                }
            })
        }
        hidden(&self.roots, cloud, false).unwrap_or(false)
    }

    /// Every cloud inside `folder`, subfolders included.
    pub fn clouds_in(&self, folder: FolderId) -> Vec<u64> {
        let mut clouds = Vec::new();
        if let Some(folder) = self.folder(folder) {
            collect(&folder.children, &mut clouds);
        }
        clouds
    }

    pub fn folder(&self, id: FolderId) -> Option<&Folder> {
        fn find(nodes: &[TreeNode], id: FolderId) -> Option<&Folder> {
            nodes.iter().find_map(|node| match node {
                TreeNode::Folder(folder) if folder.id == id => Some(folder),
                TreeNode::Folder(folder) => find(&folder.children, id),
                TreeNode::Cloud(_) => None,
            })
        }
        find(&self.roots, id)
    }

    pub fn folder_mut(&mut self, id: FolderId) -> Option<&mut Folder> {
        fn find(nodes: &mut [TreeNode], id: FolderId) -> Option<&mut Folder> {
            for node in nodes {
                if let TreeNode::Folder(folder) = node {
                    if folder.id == id {
                        return Some(folder);
                    }
                    if let Some(found) = find(&mut folder.children, id) {
                        return Some(found);
                    }
                }
            }
            None
        }
        find(&mut self.roots, id)
    }

    /// A new folder holding `containing`, placed where the first of them
    /// was, else at the end of the top level.
    pub fn new_folder(&mut self, name: &str, containing: &[u64]) -> FolderId {
        let id = FolderId(self.next_id);
        self.next_id += 1;
        let folder = TreeNode::Folder(Folder {
            id,
            name: name.to_owned(),
            open: true,
            visible: true,
            children: Vec::new(),
        });
        match containing.first() {
            Some(&first) if contains(&self.roots, NodeRef::Cloud(first)) => {
                place(
                    &mut self.roots,
                    NodeRef::Cloud(first),
                    false,
                    &mut Some(folder),
                );
            }
            _ => self.roots.push(folder),
        }
        let children = containing
            .iter()
            .filter_map(|&cloud| take(&mut self.roots, NodeRef::Cloud(cloud)))
            .collect();
        if let Some(folder) = self.folder_mut(id) {
            folder.children = children;
        }
        id
    }

    /// Removes the folder; its children take its place.
    pub fn remove_folder(&mut self, id: FolderId) {
        fn lift(nodes: &mut Vec<TreeNode>, id: FolderId) -> bool {
            if let Some(index) = nodes
                .iter()
                .position(|node| node.node_ref() == NodeRef::Folder(id))
            {
                if let TreeNode::Folder(folder) = nodes.remove(index) {
                    nodes.splice(index..index, folder.children);
                }
                return true;
            }
            nodes.iter_mut().any(|node| match node {
                TreeNode::Folder(folder) => lift(&mut folder.children, id),
                TreeNode::Cloud(_) => false,
            })
        }
        lift(&mut self.roots, id);
    }

    pub fn move_node(&mut self, node: NodeRef, to: DropAt) -> Result<(), &'static str> {
        let target = match to {
            DropAt::Before(target) | DropAt::After(target) => Some(target),
            DropAt::Into(folder) => Some(NodeRef::Folder(folder)),
            DropAt::End => None,
        };
        if let (NodeRef::Folder(id), Some(target)) = (node, target) {
            let folder = self
                .folder(id)
                .ok_or("That folder is no longer in the tree")?;
            if target == node || contains(&folder.children, target) {
                return Err("A folder cannot go inside itself");
            }
        }
        if !contains(&self.roots, node) || target.is_some_and(|t| !contains(&self.roots, t)) {
            return Err("That item is no longer in the tree");
        }
        if target == Some(node) {
            return Ok(());
        }
        let moved = take(&mut self.roots, node);
        match to {
            DropAt::End => self.roots.extend(moved),
            DropAt::Into(folder) => {
                if let Some(folder) = self.folder_mut(folder) {
                    folder.children.extend(moved);
                }
            }
            DropAt::Before(target) | DropAt::After(target) => {
                let mut moved = moved;
                place(
                    &mut self.roots,
                    target,
                    matches!(to, DropAt::After(_)),
                    &mut moved,
                );
            }
        }
        Ok(())
    }
}

fn contains(nodes: &[TreeNode], node: NodeRef) -> bool {
    nodes.iter().any(|n| {
        n.node_ref() == node
            || matches!(n, TreeNode::Folder(folder) if contains(&folder.children, node))
    })
}

fn collect(nodes: &[TreeNode], clouds: &mut Vec<u64>) {
    for node in nodes {
        match node {
            TreeNode::Cloud(id) => clouds.push(*id),
            TreeNode::Folder(folder) => collect(&folder.children, clouds),
        }
    }
}

/// Removes `node` wherever it is.
fn take(nodes: &mut Vec<TreeNode>, node: NodeRef) -> Option<TreeNode> {
    if let Some(index) = nodes.iter().position(|n| n.node_ref() == node) {
        return Some(nodes.remove(index));
    }
    nodes.iter_mut().find_map(|n| match n {
        TreeNode::Folder(folder) => take(&mut folder.children, node),
        TreeNode::Cloud(_) => None,
    })
}

/// Inserts `item` next to `target`; leaves it in `item` when `target` is missing.
fn place(nodes: &mut Vec<TreeNode>, target: NodeRef, after: bool, item: &mut Option<TreeNode>) {
    if let Some(index) = nodes.iter().position(|n| n.node_ref() == target) {
        nodes.splice(
            index + usize::from(after)..index + usize::from(after),
            item.take(),
        );
        return;
    }
    for n in nodes {
        if let (TreeNode::Folder(folder), Some(_)) = (n, &item) {
            place(&mut folder.children, target, after, item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: u64, children: Vec<TreeNode>) -> TreeNode {
        TreeNode::Folder(Folder {
            id: FolderId(id),
            name: "F".to_owned(),
            open: true,
            visible: true,
            children,
        })
    }

    fn c(id: u64) -> TreeNode {
        TreeNode::Cloud(id)
    }

    /// [1, F0{[2, F1{[3]}]}, 4]
    fn nested() -> CloudTree {
        CloudTree::from_roots(vec![
            c(1),
            folder(UNNUMBERED.0, vec![c(2), folder(UNNUMBERED.0, vec![c(3)])]),
            c(4),
        ])
    }

    #[test]
    fn from_roots_numbers_folders_and_order_is_depth_first() {
        let tree = nested();
        assert_eq!(tree.order(), [1, 2, 3, 4]);
        assert_eq!(tree.clouds_in(FolderId(0)), [2, 3]);
        assert_eq!(tree.clouds_in(FolderId(1)), [3]);
        assert_eq!(tree.folder(FolderId(1)).unwrap().children, [c(3)]);
    }

    #[test]
    fn folder_ids_survive_and_fill_gaps() {
        let mut tree = CloudTree::from_roots(vec![
            folder(7, vec![]),
            folder(UNNUMBERED.0, vec![]),
            folder(2, vec![]),
        ]);
        let ids: Vec<_> = tree
            .roots
            .iter()
            .map(|node| match node {
                TreeNode::Folder(f) => f.id.0,
                TreeNode::Cloud(_) => unreachable!(),
            })
            .collect();
        assert_eq!(ids, [7, 8, 2]);
        assert_eq!(tree.new_folder("N", &[]), FolderId(9));
    }

    #[test]
    fn insert_is_idempotent_and_remove_finds_nested_clouds() {
        let mut tree = nested();
        tree.insert(3);
        tree.insert(5);
        tree.remove_cloud(3);
        assert_eq!(tree.order(), [1, 2, 4, 5]);
    }

    #[test]
    fn folder_off_hides_descendants() {
        // G{F{a, b}}
        let mut tree = CloudTree::from_roots(vec![folder(
            UNNUMBERED.0,
            vec![folder(UNNUMBERED.0, vec![c(1), c(2)])],
        )]);
        assert!(!tree.hidden_by_folder(1));
        tree.folder_mut(FolderId(0)).unwrap().visible = false;
        assert!(tree.hidden_by_folder(1) && tree.hidden_by_folder(2));
        tree.folder_mut(FolderId(0)).unwrap().visible = true;
        tree.folder_mut(FolderId(1)).unwrap().visible = false;
        assert!(tree.hidden_by_folder(2));
        assert!(!tree.hidden_by_folder(7));
    }

    #[test]
    fn new_folder_takes_the_first_clouds_place() {
        let mut tree = CloudTree::from_roots(vec![c(1), c(2), c(3)]);
        let id = tree.new_folder("New", &[2, 3]);
        assert_eq!(
            tree.roots,
            [
                c(1),
                TreeNode::Folder(Folder {
                    id,
                    name: "New".to_owned(),
                    open: true,
                    visible: true,
                    children: vec![c(2), c(3)],
                })
            ]
        );
        let empty = tree.new_folder("Empty", &[]);
        assert_ne!(empty, id);
        assert_eq!(tree.roots.len(), 3);
    }

    #[test]
    fn a_folder_cannot_go_inside_itself() {
        let mut tree = nested();
        let before = tree.clone();
        let g = NodeRef::Folder(FolderId(0));
        for to in [
            DropAt::Into(FolderId(1)),
            DropAt::Into(FolderId(0)),
            DropAt::Before(NodeRef::Cloud(3)),
            DropAt::After(g),
        ] {
            assert_eq!(
                tree.move_node(g, to),
                Err("A folder cannot go inside itself")
            );
        }
        assert_eq!(tree, before);
    }

    #[test]
    fn removing_a_folder_lifts_children_in_place() {
        let mut tree = nested();
        tree.remove_folder(FolderId(0));
        assert_eq!(tree.roots, [c(1), c(2), folder(1, vec![c(3)]), c(4)]);
    }

    #[test]
    fn move_reorders_and_nests() {
        let mut tree = nested();
        tree.move_node(NodeRef::Cloud(4), DropAt::After(NodeRef::Cloud(2)))
            .unwrap();
        assert_eq!(tree.order(), [1, 2, 4, 3]);
        assert_eq!(tree.clouds_in(FolderId(0)), [2, 4, 3]);
        tree.move_node(NodeRef::Cloud(1), DropAt::Before(NodeRef::Cloud(3)))
            .unwrap();
        assert_eq!(tree.clouds_in(FolderId(1)), [1, 3]);
        tree.move_node(NodeRef::Cloud(2), DropAt::Into(FolderId(1)))
            .unwrap();
        assert_eq!(tree.clouds_in(FolderId(1)), [1, 3, 2]);
        tree.move_node(NodeRef::Folder(FolderId(1)), DropAt::End)
            .unwrap();
        assert_eq!(tree.roots.len(), 2);
        assert_eq!(tree.order(), [4, 1, 3, 2]);
        tree.move_node(NodeRef::Cloud(3), DropAt::After(NodeRef::Cloud(3)))
            .unwrap();
        assert_eq!(tree.order(), [4, 1, 3, 2]);
        assert!(tree
            .move_node(NodeRef::Cloud(3), DropAt::Before(NodeRef::Cloud(99)))
            .is_err());
        assert_eq!(tree.order(), [4, 1, 3, 2]);
    }
}
