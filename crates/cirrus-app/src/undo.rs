use cirrus_render::{ClipBox, CloudKey, Transform};

use crate::analysis::{AnalysisRun, FieldRecord, Shown};
use crate::transform_steps::TransformStep;
use crate::views::ViewsState;

/// History steps a transform command appended (`added`) and removed
/// (`dropped`) at the end of its cloud's steps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepChange {
    pub added: Vec<TransformStep>,
    pub dropped: Vec<TransformStep>,
}

/// Whose clip box a command changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipTarget {
    Scene,
    Cloud(CloudKey),
}

#[derive(Clone, Debug)]
pub enum EditCommand {
    Transform {
        key: CloudKey,
        before: Transform,
        after: Transform,
        steps: StepChange,
    },
    Clip {
        target: ClipTarget,
        before: Option<ClipBox>,
        after: Option<ClipBox>,
    },
    /// An edit layer was added; undo disables it, redo enables it again.
    AddLayer { key: CloudKey, layer_id: u64 },
    /// An edit layer was restored (disabled); undo enables it again.
    Restore { key: CloudKey, layer_id: u64 },
    /// The saved views or path settings changed.
    Views {
        before: ViewsState,
        after: ViewsState,
    },
    /// An analysis run was removed with its fields and `shown` entries; undo
    /// puts all three back.
    RemoveRun {
        run: AnalysisRun,
        fields: Vec<FieldRecord>,
        shown: Vec<(u64, Shown)>,
    },
    /// A cloud was added; undo shelves it, redo brings it back.
    AddCloud { key: CloudKey },
    /// Clouds were hidden (a merge's originals); undo shows them, redo hides them.
    HideClouds { keys: Vec<CloudKey> },
    /// Several clouds' `Transform` commands as one step (a handle drag).
    Group(Vec<EditCommand>),
}

/// Bounded edit history. Commands move between the stacks; applying them is
/// the scene's job, so undo and redo never record new commands.
#[derive(Default)]
pub struct UndoStack {
    undo: Vec<EditCommand>,
    redo: Vec<EditCommand>,
    draft: Option<Draft>,
}

/// What a closed draft leaves.
pub struct Draft {
    /// Commands recorded since the start, oldest first.
    pub commands: Vec<EditCommand>,
    /// Scene revision when the draft began.
    pub revision: u64,
    /// Pushes, undos and redos the draft saw.
    pub ops: u64,
}

const MAX_COMMANDS: usize = 128;

impl EditCommand {
    /// Whether the command changes cloud `key`; a group touches every
    /// cloud of its inner commands.
    pub fn touches(&self, key: CloudKey) -> bool {
        match self {
            Self::Views { .. } | Self::RemoveRun { .. } => false,
            Self::Clip { target, .. } => *target == ClipTarget::Cloud(key),
            Self::Transform { key: own, .. }
            | Self::AddLayer { key: own, .. }
            | Self::Restore { key: own, .. }
            | Self::AddCloud { key: own } => *own == key,
            Self::HideClouds { keys } => keys.contains(&key),
            Self::Group(commands) => commands.iter().any(|command| command.touches(key)),
        }
    }

    /// Whether the command changes cloud `key` other than by adding it. A
    /// closed cloud's hiding is moot, so it never takes the step with it.
    fn changes(&self, key: CloudKey) -> bool {
        match self {
            Self::AddCloud { .. } | Self::HideClouds { .. } => false,
            Self::Group(commands) => commands.iter().any(|command| command.changes(key)),
            other => other.touches(key),
        }
    }

    fn adds_cloud(&self, key: CloudKey) -> bool {
        match self {
            Self::AddCloud { key: own } => *own == key,
            Self::Group(commands) => commands.iter().any(|command| command.adds_cloud(key)),
            _ => false,
        }
    }
}

impl UndoStack {
    /// Names of the field files removed runs still need, over undo and redo.
    pub fn removed_fields(&self) -> Vec<String> {
        self.undo
            .iter()
            .chain(&self.redo)
            .chain(self.draft.iter().flat_map(|d| &d.commands))
            .flat_map(|command| match command {
                EditCommand::RemoveRun { fields, .. } => fields.as_slice(),
                _ => &[],
            })
            .filter_map(|field| field.path.rsplit('/').next().map(str::to_owned))
            .collect()
    }

    /// Points removed runs' fields at the files a save moved them to
    /// (`(field id, new path)`), over undo, redo and the draft.
    pub fn rename_fields(&mut self, moved: &[(u64, String)]) {
        let draft = self.draft.iter_mut().flat_map(|d| &mut d.commands);
        for command in self.undo.iter_mut().chain(&mut self.redo).chain(draft) {
            if let EditCommand::RemoveRun { fields, .. } = command {
                for field in fields {
                    if let Some((_, path)) = moved.iter().find(|(id, _)| *id == field.id) {
                        field.path = path.clone();
                    }
                }
            }
        }
    }

    /// Records an accepted edit, clears redo and drops the oldest command
    /// beyond the bound.
    pub fn push(&mut self, command: EditCommand) {
        self.redo.clear();
        if let Some(draft) = &mut self.draft {
            draft.ops += 1;
            draft.commands.push(command);
            return;
        }
        self.undo.push(command);
        if self.undo.len() > MAX_COMMANDS {
            self.undo.remove(0);
        }
    }

    #[cfg(test)]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.list().is_empty()
    }

    fn list(&self) -> &Vec<EditCommand> {
        self.draft.as_ref().map_or(&self.undo, |d| &d.commands)
    }

    /// Opens a draft: its commands stay above the normal history, which undo
    /// cannot reach until the draft ends. No-op while one is open.
    pub fn begin_draft(&mut self, revision: u64) {
        self.draft.get_or_insert(Draft {
            commands: Vec::new(),
            revision,
            ops: 0,
        });
    }

    /// Commands in the open draft, `None` without one.
    pub fn draft_len(&self) -> Option<usize> {
        self.draft.as_ref().map(|d| d.commands.len())
    }

    /// Pushes, undos and redos the open draft saw, `None` without one.
    pub fn draft_ops(&self) -> Option<u64> {
        self.draft.as_ref().map(|d| d.ops)
    }

    /// Closes the draft; redo is cleared when it saw any op.
    pub fn end_draft(&mut self) -> Option<Draft> {
        let draft = self.draft.take()?;
        if draft.ops > 0 {
            self.redo.clear();
        }
        Some(draft)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Whether some redo entry would add cloud `key` back.
    pub fn redo_adds(&self, key: CloudKey) -> bool {
        self.redo.iter().any(|command| command.adds_cloud(key))
    }

    /// Makes the undoable `AddLayer` of `layer_id` one step with `command`;
    /// false when undo cannot reach that entry (undone or dropped).
    pub fn join(&mut self, layer_id: u64, command: EditCommand) -> bool {
        let draft = self.draft.iter_mut().flat_map(|d| &mut d.commands);
        join_in(self.undo.iter_mut().chain(draft), layer_id, command)
    }

    /// Like [`UndoStack::join`] for an `AddLayer` undone meanwhile: redo
    /// then brings `command` back with it.
    pub fn join_redo(&mut self, layer_id: u64, command: EditCommand) -> bool {
        join_in(self.redo.iter_mut(), layer_id, command)
    }

    pub fn undo(&mut self) -> Option<EditCommand> {
        let command = match &mut self.draft {
            Some(draft) => {
                let command = draft.commands.pop()?;
                draft.ops += 1;
                command
            }
            None => self.undo.pop()?,
        };
        self.redo.push(command.clone());
        Some(command)
    }

    pub fn redo(&mut self) -> Option<EditCommand> {
        let command = self.redo.pop()?;
        match &mut self.draft {
            Some(draft) => {
                draft.ops += 1;
                draft.commands.push(command.clone());
            }
            None => self.undo.push(command.clone()),
        }
        Some(command)
    }

    /// Drops the steps of a discarded layer, inside groups too: a split
    /// whose deletion failed keeps its part as a step of its own.
    pub fn remove_layer(&mut self, id: u64) {
        self.retain(|command| {
            prune(command, &|command| {
                matches!(command, EditCommand::AddLayer { layer_id, .. }
                    | EditCommand::Restore { layer_id, .. } if *layer_id == id)
            })
        });
    }

    /// Drops every command of a closed or replaced cloud generation. A step
    /// that only added it (a split part) keeps its other commands, so
    /// removing the part leaves the source's deletion undoable.
    pub fn remove_cloud(&mut self, key: CloudKey) {
        let added = |command: &EditCommand| matches!(command, EditCommand::AddCloud { key: own } if *own == key);
        self.retain(|command| !command.changes(key) && prune(command, &added));
    }

    fn retain(&mut self, mut keep: impl FnMut(&mut EditCommand) -> bool) {
        self.undo.retain_mut(&mut keep);
        self.redo.retain_mut(&mut keep);
        if let Some(draft) = &mut self.draft {
            draft.commands.retain_mut(keep);
        }
    }
}

/// Removes the commands `drop` picks from `command` and its groups; false
/// when nothing is left of it.
fn prune(command: &mut EditCommand, drop: &impl Fn(&EditCommand) -> bool) -> bool {
    if let EditCommand::Group(commands) = command {
        commands.retain_mut(|command| prune(command, drop));
        return !commands.is_empty();
    }
    !drop(command)
}

/// Groups the first `AddLayer` of `layer_id` in `entries` with `command`.
fn join_in<'a>(
    mut entries: impl Iterator<Item = &'a mut EditCommand>,
    layer_id: u64,
    command: EditCommand,
) -> bool {
    let Some(entry) = entries.find_map(|entry| added_layer(entry, layer_id)) else {
        return false;
    };
    let added = std::mem::replace(entry, EditCommand::Group(Vec::new()));
    *entry = EditCommand::Group(vec![added, command]);
    true
}

/// The `AddLayer` of `layer_id` in `command`, itself or inside its groups.
fn added_layer(command: &mut EditCommand, layer_id: u64) -> Option<&mut EditCommand> {
    if matches!(command, EditCommand::AddLayer { layer_id: id, .. } if *id == layer_id) {
        return Some(command);
    }
    match command {
        EditCommand::Group(commands) => commands
            .iter_mut()
            .find_map(|command| added_layer(command, layer_id)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use cirrus_render::{CloudKey, Transform};

    use super::{ClipTarget, EditCommand, UndoStack};

    #[test]
    fn new_edit_clears_redo() {
        let mut history = UndoStack::default();
        let key = CloudKey {
            id: 1,
            generation: 1,
        };
        let before = Transform::identity(glam::DVec3::ZERO);
        let mut after = before;
        after.translation = glam::DVec3::X;
        history.push(EditCommand::Transform {
            key,
            before,
            after,
            steps: Default::default(),
        });
        assert!(history.undo().is_some());
        history.push(EditCommand::Clip {
            target: ClipTarget::Cloud(key),
            before: None,
            after: None,
        });
        assert!(history.redo().is_none());
    }

    #[test]
    fn history_is_bounded_and_drops_closed_generations() {
        let mut history = UndoStack::default();
        let old = CloudKey {
            id: 1,
            generation: 1,
        };
        let new = CloudKey {
            id: 1,
            generation: 2,
        };
        for key in [old, new].into_iter().cycle().take(130) {
            history.push(EditCommand::Clip {
                target: ClipTarget::Cloud(key),
                before: None,
                after: None,
            });
        }
        assert_eq!(history.undo.len(), 128);
        history.remove_cloud(old);
        assert_eq!(history.undo.len(), 64);
        assert!(history.undo.iter().all(|command| command.touches(new)));
    }

    fn clip(target: ClipTarget) -> EditCommand {
        EditCommand::Clip {
            target,
            before: None,
            after: None,
        }
    }

    #[test]
    fn draft_undo_stops_at_the_floor() {
        let mut history = UndoStack::default();
        history.push(clip(ClipTarget::Scene));
        history.begin_draft(0);
        history.push(clip(ClipTarget::Scene));
        history.push(clip(ClipTarget::Scene));
        assert!(history.undo().is_some());
        assert!(history.undo().is_some());
        assert!(history.undo().is_none());
        assert!(!history.can_undo());
        let draft = history.end_draft().unwrap();
        assert!(draft.commands.is_empty());
        assert_eq!(draft.ops, 4);
        assert!(!history.can_redo());
        assert!(history.undo().is_some());
    }

    #[test]
    fn draft_survives_the_bound_and_cloud_removal() {
        let mut history = UndoStack::default();
        let old = CloudKey {
            id: 1,
            generation: 1,
        };
        for _ in 0..127 {
            history.push(clip(ClipTarget::Cloud(old)));
        }
        history.begin_draft(0);
        for _ in 0..130 {
            history.push(clip(ClipTarget::Scene));
        }
        assert_eq!(history.draft_len(), Some(130));
        assert_eq!(history.undo.len(), 127);
        history.remove_cloud(old);
        assert_eq!(history.undo.len(), 0);
        assert_eq!(history.draft_len(), Some(130));
    }

    #[test]
    fn join_reaches_only_an_undoable_add_layer() {
        let mut history = UndoStack::default();
        let (source, part) = (
            CloudKey {
                id: 1,
                generation: 1,
            },
            CloudKey {
                id: 2,
                generation: 1,
            },
        );
        let add_cloud = EditCommand::AddCloud { key: part };
        history.push(EditCommand::AddLayer {
            key: source,
            layer_id: 7,
        });
        history.push(clip(ClipTarget::Scene));
        assert!(!history.join(8, add_cloud.clone()));
        assert!(history.join(7, add_cloud.clone()));
        assert_eq!(history.undo_len(), 2);
        // Already grouped: the layer is still found.
        assert!(history.join(7, add_cloud.clone()));
        assert_eq!(history.undo_len(), 2);
        let mut nested = UndoStack::default();
        nested.push(EditCommand::AddLayer {
            key: source,
            layer_id: 7,
        });
        assert!(nested.join(7, add_cloud.clone()) && nested.join(7, add_cloud.clone()));
        assert!(nested.undo().is_some());
        assert!(nested.redo_adds(part));
        // Removing the part keeps the source's deletion step.
        nested.remove_cloud(part);
        assert!(!nested.can_undo() && !nested.redo_adds(part));
        assert!(nested.redo().is_some_and(|step| step.touches(source)));
        history.undo();
        history.undo();
        assert!(history.redo_adds(part));
        // Undone before the part arrived: nothing to join.
        let mut history = UndoStack::default();
        history.push(EditCommand::AddLayer {
            key: source,
            layer_id: 7,
        });
        history.undo();
        assert!(!history.join(7, add_cloud.clone()));
        assert!(!history.redo_adds(part));
        // It joins the redo entry instead, and redo brings both back.
        assert!(history.join_redo(7, add_cloud.clone()));
        assert!(history.redo_adds(part));
        assert!(history.redo().is_some_and(|step| step.touches(part)));
        assert!(!history.join_redo(7, add_cloud));
    }

    #[test]
    fn a_split_step_loses_only_the_removed_part_or_layer() {
        let (source, part) = (
            CloudKey {
                id: 1,
                generation: 1,
            },
            CloudKey {
                id: 2,
                generation: 1,
            },
        );
        let split = || {
            EditCommand::Group(vec![
                EditCommand::AddLayer {
                    key: source,
                    layer_id: 7,
                },
                EditCommand::AddCloud { key: part },
            ])
        };
        let only = |step: Option<EditCommand>| match step {
            Some(EditCommand::Group(commands)) if commands.len() == 1 => commands[0].clone(),
            other => panic!("{other:?}"),
        };
        let mut history = UndoStack::default();
        history.push(split());
        history.remove_cloud(part);
        let left = only(history.undo());
        assert!(matches!(left, EditCommand::AddLayer { layer_id: 7, .. }));
        // The source going takes the whole step.
        history.push(split());
        history.remove_cloud(source);
        assert!(!history.can_undo());
        // A failed deletion leaves the part its own step.
        history.push(split());
        history.remove_layer(7);
        let left = only(history.undo());
        assert!(matches!(left, EditCommand::AddCloud { key } if key == part));
        // Nothing left of a group: it goes.
        history.push(EditCommand::Group(vec![EditCommand::AddCloud {
            key: part,
        }]));
        history.remove_cloud(part);
        assert!(!history.can_undo());
    }

    #[test]
    fn a_merge_step_survives_a_closed_original() {
        let key = |id| CloudKey { id, generation: 1 };
        let (a, b, merged) = (key(1), key(2), key(3));
        let step = || {
            EditCommand::Group(vec![
                EditCommand::AddCloud { key: merged },
                EditCommand::HideClouds { keys: vec![a, b] },
            ])
        };
        let mut history = UndoStack::default();
        history.push(step());
        assert!(step().touches(a) && step().touches(merged));
        // Closing an original leaves the merged cloud undoable.
        history.remove_cloud(a);
        assert!(history.undo().is_some_and(|step| step.touches(merged)));
        // Closing the merged cloud leaves the originals' hiding undoable.
        history.push(step());
        history.remove_cloud(merged);
        assert!(history.undo().is_some_and(|step| step.touches(b)));
        assert!(!history.can_undo());
    }

    #[test]
    fn an_untouched_draft_keeps_redo() {
        let mut history = UndoStack::default();
        history.push(clip(ClipTarget::Scene));
        history.undo();
        history.begin_draft(0);
        assert_eq!(history.end_draft().unwrap().ops, 0);
        assert!(history.can_redo());
    }
}
