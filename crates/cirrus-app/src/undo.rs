use cirrus_render::{ClipBox, CloudKey, Transform};

use crate::transform_steps::TransformStep;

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
    /// Several clouds' `Transform` commands as one step (a handle drag).
    Group(Vec<EditCommand>),
}

/// Bounded edit history. Commands move between the stacks; applying them is
/// the scene's job, so undo and redo never record new commands.
#[derive(Default)]
pub struct UndoStack {
    undo: Vec<EditCommand>,
    redo: Vec<EditCommand>,
}

const MAX_COMMANDS: usize = 128;

impl EditCommand {
    /// Whether the command changes cloud `key`; a group touches every
    /// cloud of its inner commands.
    pub fn touches(&self, key: CloudKey) -> bool {
        match self {
            Self::Clip { target, .. } => *target == ClipTarget::Cloud(key),
            Self::Transform { key: own, .. }
            | Self::AddLayer { key: own, .. }
            | Self::Restore { key: own, .. } => *own == key,
            Self::Group(commands) => commands.iter().any(|command| command.touches(key)),
        }
    }
}

impl UndoStack {
    /// Records an accepted edit, clears redo and drops the oldest command
    /// beyond the bound.
    pub fn push(&mut self, command: EditCommand) {
        self.redo.clear();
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
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Option<EditCommand> {
        let command = self.undo.pop()?;
        self.redo.push(command.clone());
        Some(command)
    }

    pub fn redo(&mut self) -> Option<EditCommand> {
        let command = self.redo.pop()?;
        self.undo.push(command.clone());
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
    }

    /// Drops every command of a closed or replaced cloud generation.
    pub fn remove_cloud(&mut self, key: CloudKey) {
        self.undo.retain(|command| !command.touches(key));
        self.redo.retain(|command| !command.touches(key));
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
}
