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
            | Self::Restore { key: own, .. } => *own == key,
            Self::Group(commands) => commands.iter().any(|command| command.touches(key)),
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

    /// Drops the steps of a discarded layer.
    pub fn remove_layer(&mut self, id: u64) {
        let other = |command: &EditCommand| {
            !matches!(command, EditCommand::AddLayer { layer_id, .. }
                | EditCommand::Restore { layer_id, .. } if *layer_id == id)
        };
        self.undo.retain(other);
        self.redo.retain(other);
        if let Some(draft) = &mut self.draft {
            draft.commands.retain(other);
        }
    }

    /// Drops every command of a closed or replaced cloud generation.
    pub fn remove_cloud(&mut self, key: CloudKey) {
        self.undo.retain(|command| !command.touches(key));
        self.redo.retain(|command| !command.touches(key));
        if let Some(draft) = &mut self.draft {
            draft.commands.retain(|command| !command.touches(key));
        }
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
    fn an_untouched_draft_keeps_redo() {
        let mut history = UndoStack::default();
        history.push(clip(ClipTarget::Scene));
        history.undo();
        history.begin_draft(0);
        assert_eq!(history.end_draft().unwrap().ops, 0);
        assert!(history.can_redo());
    }
}
