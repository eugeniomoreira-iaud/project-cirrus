//! The command registry: every action a menu, shortcut or button can run.
//! `CirrusApp::run_command` is the single place that runs them.

use cirrus_core::edits::FILTERS;
use cirrus_render::ColorMode;
use eframe::egui::{Key, KeyboardShortcut, Modifiers};
use egui_phosphor::regular as icons;

use crate::app::{Panel, Tool};
use crate::handles::TransformMode;

/// Menu index into `FILTERS`.
pub type FilterKind = usize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    OpenCloud,
    OpenOctree,
    OpenScene,
    SaveScene,
    SaveSceneAs,
    ExportLas,
    ExportReport,
    Quit,
    Undo,
    Redo,
    DeleteSelection,
    AssignLastClass,
    AssignClass(u32),
    NewClassFromSelection,
    ResetTransform,
    ResetClip,
    /// Selects every eligible point: clears the pending selection, then inverts nothing.
    SelectAll,
    InvertSelection,
    /// Esc: cancels a measure endpoint, drops the pending selection or plane
    /// picks, else returns to Navigate.
    ClearSelection,
    FitSelected,
    FitAll,
    ViewFront,
    ViewSide,
    ViewTop,
    ToggleProjection,
    ColorBy(ColorMode),
    ToggleEdl,
    NewClass,
    RestoreAllDeleted,
    Filter(FilterKind),
    FiltersGuide,
    CommandPalette,
    KeyboardShortcuts,
    Tool(Tool),
    /// Opens the Transform tool with its arrows or rings.
    TransformMode(TransformMode),
    ToggleDebugMode,
    OpenLogFolder,
    /// Closes an open panel, else opens it.
    TogglePanel(Panel),
    TogglePanelIcons,
    ResetLayout,
}

impl Command {
    pub fn label(self) -> String {
        match self {
            Self::OpenCloud => "Open cloud…".into(),
            Self::OpenOctree => "Open .octree folder…".into(),
            Self::OpenScene => "Open scene…".into(),
            Self::SaveScene => "Save scene".into(),
            Self::SaveSceneAs => "Save scene as…".into(),
            Self::ExportLas => "Export LAS/LAZ…".into(),
            Self::ExportReport => "Export processing report…".into(),
            Self::Quit => "Quit".into(),
            Self::Undo => "Undo".into(),
            Self::Redo => "Redo".into(),
            Self::DeleteSelection => "Delete selection".into(),
            Self::AssignLastClass => "Assign last class".into(),
            // The menu names each entry after its class.
            Self::AssignClass(_) => String::new(),
            Self::NewClassFromSelection => "New class from selection…".into(),
            Self::ResetTransform => "Reset transform".into(),
            Self::ResetClip => "Reset clip box".into(),
            Self::InvertSelection => "Invert selection".into(),
            Self::SelectAll => "Select all".into(),
            Self::ClearSelection => "Clear".into(),
            Self::FitSelected => "Fit selected".into(),
            Self::FitAll => "Fit all".into(),
            Self::ViewFront => "Front view".into(),
            Self::ViewSide => "Side view".into(),
            Self::ViewTop => "Top view".into(),
            Self::ToggleProjection => "Perspective / orthographic".into(),
            Self::ColorBy(mode) => match mode {
                ColorMode::Rgb => "RGB",
                ColorMode::Intensity => "Intensity",
                ColorMode::Classification => "Classification",
                ColorMode::Elevation => "Elevation",
                ColorMode::Uniform(_) => "Uniform",
                ColorMode::Scalar { .. } => "Residual",
            }
            .into(),
            Self::ToggleEdl => "Eye-dome lighting".into(),
            Self::NewClass => "New class…".into(),
            Self::RestoreAllDeleted => "Restore all deleted".into(),
            Self::Filter(kind) => format!("{}…", FILTERS[kind].name),
            Self::FiltersGuide => "Filters guide…".into(),
            Self::CommandPalette => "Command palette".into(),
            Self::KeyboardShortcuts => "Keyboard shortcuts".into(),
            Self::Tool(tool) => match tool {
                Tool::Navigate => "Navigate",
                Tool::Transform => "Transform",
                Tool::Clip => "Clip box",
                Tool::Inspect => "Inspect",
                Tool::Measure => "Measure",
                Tool::Lasso => "Lasso select",
                Tool::Plane => "Plane",
                Tool::AlignPairs => "Align by pairs",
                Tool::Register => "Fine align (ICP)",
            }
            .into(),
            Self::TransformMode(TransformMode::Move) => "Move".into(),
            Self::TransformMode(TransformMode::Rotate) => "Rotate".into(),
            Self::ToggleDebugMode => "Debug mode".into(),
            Self::OpenLogFolder => "Open log folder".into(),
            // The palette says Show or Hide.
            Self::TogglePanel(panel) => panel.name().into(),
            Self::TogglePanelIcons => "Collapse panels to icons".into(),
            Self::ResetLayout => "Reset layout".into(),
        }
    }

    /// The key that runs this command. `Esc` is not here: it runs
    /// `ClearSelection`, whose fallback ends in Navigate.
    pub fn shortcut(self) -> Option<KeyboardShortcut> {
        let (modifiers, key) = match self {
            Self::OpenCloud => (Modifiers::COMMAND, Key::O),
            Self::SaveScene => (Modifiers::COMMAND, Key::S),
            Self::SaveSceneAs => (Modifiers::COMMAND | Modifiers::SHIFT, Key::S),
            Self::ExportLas => (Modifiers::COMMAND, Key::E),
            Self::Quit => (Modifiers::COMMAND, Key::Q),
            Self::CommandPalette => (Modifiers::COMMAND, Key::K),
            Self::KeyboardShortcuts => (Modifiers::COMMAND, Key::Slash),
            Self::Undo => (Modifiers::COMMAND, Key::Z),
            Self::Redo => (Modifiers::COMMAND, Key::Y),
            Self::DeleteSelection => (Modifiers::NONE, Key::Delete),
            Self::AssignLastClass => (Modifiers::NONE, Key::Enter),
            Self::SelectAll => (Modifiers::COMMAND, Key::A),
            Self::InvertSelection => (Modifiers::COMMAND, Key::I),
            Self::FitSelected => (Modifiers::NONE, Key::F),
            Self::FitAll => (Modifiers::SHIFT, Key::F),
            Self::ViewFront => (Modifiers::NONE, Key::Num1),
            Self::ViewSide => (Modifiers::NONE, Key::Num3),
            Self::ViewTop => (Modifiers::NONE, Key::Num7),
            Self::ToggleProjection => (Modifiers::NONE, Key::Num5),
            Self::ToggleEdl => (Modifiers::NONE, Key::E),
            Self::Tool(Tool::Transform) => (Modifiers::NONE, Key::T),
            Self::Tool(Tool::Clip) => (Modifiers::NONE, Key::C),
            Self::Tool(Tool::Inspect) => (Modifiers::NONE, Key::I),
            Self::Tool(Tool::Measure) => (Modifiers::NONE, Key::M),
            Self::Tool(Tool::Lasso) => (Modifiers::NONE, Key::L),
            Self::Tool(Tool::Plane) => (Modifiers::NONE, Key::P),
            Self::Tool(Tool::AlignPairs) => (Modifiers::NONE, Key::R),
            Self::Tool(Tool::Register) => (Modifiers::SHIFT, Key::R),
            _ => return None,
        };
        Some(KeyboardShortcut::new(modifiers, key))
    }

    /// The design-system spelling of the key, for menus and tooltips.
    pub fn shortcut_text(self) -> Option<&'static str> {
        Some(match self {
            Self::OpenCloud => "Ctrl O",
            Self::SaveScene => "Ctrl S",
            Self::SaveSceneAs => "Ctrl Shift S",
            Self::ExportLas => "Ctrl E",
            Self::Quit => "Ctrl Q",
            Self::CommandPalette => "Ctrl K",
            Self::KeyboardShortcuts => "Ctrl /",
            Self::Undo => "Ctrl Z",
            Self::Redo => "Ctrl Y",
            Self::DeleteSelection => "Del",
            Self::AssignLastClass => "Enter",
            Self::SelectAll => "Ctrl A",
            Self::InvertSelection => "Ctrl I",
            Self::ClearSelection | Self::Tool(Tool::Navigate) => "Esc",
            Self::FitSelected => "F",
            Self::FitAll => "Shift F",
            Self::ViewFront => "1",
            Self::ViewSide => "3",
            Self::ViewTop => "7",
            Self::ToggleProjection => "5",
            Self::ToggleEdl => "E",
            Self::Tool(Tool::Transform) => "T",
            Self::Tool(Tool::Clip) => "C",
            Self::Tool(Tool::Inspect) => "I",
            Self::Tool(Tool::Measure) => "M",
            Self::Tool(Tool::Lasso) => "L",
            Self::Tool(Tool::Plane) => "P",
            Self::Tool(Tool::AlignPairs) => "R",
            Self::Tool(Tool::Register) => "Shift R",
            _ => return None,
        })
    }

    pub fn icon(self) -> Option<&'static str> {
        Some(match self {
            Self::OpenCloud => icons::FILE,
            Self::OpenOctree => icons::FOLDER,
            Self::OpenScene => icons::FILE_CLOUD,
            Self::SaveScene => icons::FLOPPY_DISK,
            Self::SaveSceneAs => icons::FLOPPY_DISK_BACK,
            Self::ExportLas => icons::EXPORT,
            Self::ExportReport => icons::FILE_TEXT,
            Self::Undo => icons::ARROW_U_UP_LEFT,
            Self::Redo => icons::ARROW_U_UP_RIGHT,
            Self::OpenLogFolder => icons::FOLDER_OPEN,
            Self::CommandPalette => icons::MAGNIFYING_GLASS,
            Self::KeyboardShortcuts => icons::KEYBOARD,
            Self::Tool(Tool::Navigate) => icons::HAND,
            Self::Tool(Tool::Transform) => icons::ARROWS_OUT_CARDINAL,
            Self::TransformMode(TransformMode::Move) => icons::ARROWS_OUT_CARDINAL,
            Self::TransformMode(TransformMode::Rotate) => icons::ARROW_CLOCKWISE,
            Self::Tool(Tool::Clip) => icons::BOUNDING_BOX,
            Self::Tool(Tool::Inspect) => icons::INFO,
            Self::Tool(Tool::Measure) => icons::RULER,
            Self::Tool(Tool::Lasso) => icons::LASSO,
            Self::Tool(Tool::Plane) => icons::POLYGON,
            Self::Tool(Tool::AlignPairs) => icons::CROSSHAIR,
            Self::Tool(Tool::Register) => icons::INTERSECT,
            Self::TogglePanel(panel) => panel.icon(),
            Self::TogglePanelIcons => icons::CARET_DOUBLE_RIGHT,
            _ => return None,
        })
    }
}

/// Every command with a shortcut; `handle_shortcuts` loops over it.
pub const KEYED: &[Command] = &[
    Command::OpenCloud,
    Command::SaveScene,
    Command::SaveSceneAs,
    Command::Quit,
    Command::CommandPalette,
    Command::KeyboardShortcuts,
    Command::Undo,
    Command::Redo,
    Command::DeleteSelection,
    Command::AssignLastClass,
    Command::SelectAll,
    Command::InvertSelection,
    Command::FitSelected,
    Command::FitAll,
    Command::ViewFront,
    Command::ViewSide,
    Command::ViewTop,
    Command::ToggleProjection,
    Command::ExportLas,
    Command::ToggleEdl,
    Command::Tool(Tool::Transform),
    Command::Tool(Tool::Clip),
    Command::Tool(Tool::Inspect),
    Command::Tool(Tool::Measure),
    Command::Tool(Tool::Lasso),
    Command::Tool(Tool::Plane),
    Command::Tool(Tool::AlignPairs),
    Command::Tool(Tool::Register),
];

pub enum MenuItem {
    Command(Command),
    /// Assign-class entries, one per class; expands at draw time.
    Classes,
    /// One `ColorBy` entry per color mode; expands at draw time.
    ColorModes,
    /// One `Filter` entry per filter; expands at draw time.
    Filters,
    /// `ToggleDebugMode` and `OpenLogFolder`.
    Diagnostics,
    /// One `TogglePanel` check row per closable panel.
    Panels,
    Separator,
}

/// The Filters menu's commands, shared by the menu and the palette.
pub fn filter_commands() -> impl Iterator<Item = Command> {
    (0..FILTERS.len()).map(Command::Filter)
}

/// The Help > Diagnostics commands, shared by the menu and the palette.
pub const DIAGNOSTICS: [Command; 2] = [Command::ToggleDebugMode, Command::OpenLogFolder];

pub struct Menu {
    pub title: &'static str,
    pub items: &'static [MenuItem],
}

use Command as C;
use MenuItem::{Command as I, Separator as S};

pub const MENUS: &[Menu] = &[
    Menu {
        title: "File",
        items: &[
            I(C::OpenCloud),
            I(C::OpenOctree),
            I(C::OpenScene),
            S,
            I(C::SaveScene),
            I(C::SaveSceneAs),
            S,
            I(C::ExportLas),
            I(C::ExportReport),
            S,
            I(C::Quit),
        ],
    },
    Menu {
        title: "Edit",
        items: &[
            I(C::Undo),
            I(C::Redo),
            S,
            I(C::DeleteSelection),
            S,
            I(C::AssignLastClass),
            MenuItem::Classes,
            I(C::NewClassFromSelection),
            S,
            I(C::ResetTransform),
            I(C::ResetClip),
        ],
    },
    Menu {
        title: "Select",
        items: &[I(C::SelectAll), I(C::InvertSelection), I(C::ClearSelection)],
    },
    Menu {
        title: "View",
        items: &[
            I(C::FitSelected),
            I(C::FitAll),
            S,
            I(C::ViewFront),
            I(C::ViewSide),
            I(C::ViewTop),
            I(C::ToggleProjection),
            S,
            MenuItem::ColorModes,
            I(C::ToggleEdl),
        ],
    },
    Menu {
        title: "Classes",
        items: &[I(C::NewClass), I(C::RestoreAllDeleted)],
    },
    Menu {
        title: "Filters",
        items: &[MenuItem::Filters],
    },
    Menu {
        title: "Tools",
        items: &[
            I(C::Tool(Tool::Navigate)),
            S,
            I(C::Tool(Tool::Lasso)),
            I(C::Tool(Tool::Plane)),
            S,
            I(C::Tool(Tool::Transform)),
            I(C::TransformMode(TransformMode::Move)),
            I(C::TransformMode(TransformMode::Rotate)),
            I(C::Tool(Tool::Clip)),
            S,
            I(C::Tool(Tool::Measure)),
            I(C::Tool(Tool::Inspect)),
            I(C::Tool(Tool::AlignPairs)),
            I(C::Tool(Tool::Register)),
        ],
    },
    Menu {
        title: "Window",
        items: &[
            MenuItem::Panels,
            S,
            I(C::TogglePanelIcons),
            S,
            I(C::ResetLayout),
        ],
    },
    Menu {
        title: "Help",
        items: &[
            I(C::CommandPalette),
            I(C::KeyboardShortcuts),
            S,
            I(C::FiltersGuide),
            S,
            MenuItem::Diagnostics,
        ],
    },
];

/// The keyboard sheet: label and key of every menu command that has a key, in menu order.
pub fn sheet_rows() -> Vec<(String, &'static str)> {
    MENUS
        .iter()
        .flat_map(|menu| menu.items)
        .filter_map(|item| match item {
            MenuItem::Command(command) => Some((command.label(), command.shortcut_text()?)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spelled(shortcut: KeyboardShortcut) -> String {
        let mut parts = Vec::new();
        if shortcut.modifiers.command {
            parts.push("Ctrl");
        }
        if shortcut.modifiers.shift {
            parts.push("Shift");
        }
        parts.push(match shortcut.logical_key {
            Key::Delete => "Del",
            key => key.symbol_or_name(),
        });
        parts.join(" ")
    }

    #[test]
    fn shortcut_text_matches_shortcut() {
        for &command in KEYED {
            let shortcut = command.shortcut().unwrap();
            assert_eq!(command.shortcut_text(), Some(spelled(shortcut).as_str()));
        }
        assert_eq!(Command::OpenCloud.shortcut_text(), Some("Ctrl O"));
        assert_eq!(Command::SaveSceneAs.shortcut_text(), Some("Ctrl Shift S"));
        assert_eq!(Command::FitAll.shortcut_text(), Some("Shift F"));
        assert_eq!(Command::DeleteSelection.shortcut_text(), Some("Del"));
        assert_eq!(Command::Tool(Tool::Navigate).shortcut(), None);
    }

    #[test]
    fn shortcuts_are_unique() {
        for (index, a) in KEYED.iter().enumerate() {
            for b in &KEYED[index + 1..] {
                assert_ne!(a.shortcut(), b.shortcut(), "{a:?} and {b:?}");
            }
        }
    }

    /// Exhaustive on purpose: a new variant fails to compile until it is
    /// given an index here and added to `all` below.
    fn variant_index(command: Command) -> usize {
        match command {
            C::OpenCloud => 0,
            C::OpenOctree => 1,
            C::OpenScene => 2,
            C::SaveScene => 3,
            C::SaveSceneAs => 4,
            C::Quit => 5,
            C::Undo => 6,
            C::Redo => 7,
            C::DeleteSelection => 8,
            C::AssignLastClass => 9,
            C::AssignClass(_) => 10,
            C::NewClassFromSelection => 11,
            C::ResetTransform => 12,
            C::ResetClip => 13,
            C::SelectAll => 14,
            C::InvertSelection => 15,
            C::ClearSelection => 16,
            C::FitSelected => 17,
            C::FitAll => 18,
            C::ViewFront => 19,
            C::ViewSide => 20,
            C::ViewTop => 21,
            C::ToggleProjection => 22,
            C::ColorBy(_) => 23,
            C::ToggleEdl => 24,
            C::NewClass => 25,
            C::RestoreAllDeleted => 26,
            C::Filter(_) => 27,
            C::FiltersGuide => 28,
            C::Tool(_) => 29,
            C::ToggleDebugMode => 30,
            C::OpenLogFolder => 31,
            C::CommandPalette => 32,
            C::KeyboardShortcuts => 33,
            C::ExportLas => 34,
            C::ExportReport => 35,
            C::TransformMode(_) => 36,
            C::TogglePanel(_) => 37,
            C::TogglePanelIcons => 38,
            C::ResetLayout => 39,
        }
    }

    #[test]
    fn keyed_lists_every_shortcut() {
        let all = [
            C::OpenCloud,
            C::OpenOctree,
            C::OpenScene,
            C::SaveScene,
            C::SaveSceneAs,
            C::Quit,
            C::Undo,
            C::Redo,
            C::DeleteSelection,
            C::AssignLastClass,
            C::AssignClass(0),
            C::NewClassFromSelection,
            C::ResetTransform,
            C::ResetClip,
            C::SelectAll,
            C::InvertSelection,
            C::ClearSelection,
            C::FitSelected,
            C::FitAll,
            C::ViewFront,
            C::ViewSide,
            C::ViewTop,
            C::ToggleProjection,
            C::ColorBy(ColorMode::Rgb),
            C::ToggleEdl,
            C::NewClass,
            C::RestoreAllDeleted,
            C::Filter(0),
            C::FiltersGuide,
            C::CommandPalette,
            C::KeyboardShortcuts,
            C::ExportLas,
            C::ExportReport,
            C::ToggleDebugMode,
            C::OpenLogFolder,
            C::TransformMode(TransformMode::Move),
            C::TransformMode(TransformMode::Rotate),
            C::TogglePanel(Panel::History),
            C::TogglePanelIcons,
            C::ResetLayout,
        ];
        let tools = [
            Tool::Navigate,
            Tool::Transform,
            Tool::Clip,
            Tool::Inspect,
            Tool::Measure,
            Tool::Lasso,
            Tool::Plane,
            Tool::AlignPairs,
            Tool::Register,
        ];
        let mut seen = std::collections::HashSet::new();
        for command in all.into_iter().chain(tools.map(C::Tool)) {
            seen.insert(variant_index(command));
            if command.shortcut().is_some() {
                assert!(KEYED.contains(&command), "{command:?} missing from KEYED");
            }
        }
        assert_eq!(seen.len(), 40);
    }

    #[test]
    fn every_command_in_one_menu() {
        // AssignClass, ColorBy, Filter and TogglePanel come from the dynamic
        // entries, and ToggleDebugMode and OpenLogFolder from Diagnostics.
        let all = [
            C::OpenCloud,
            C::OpenOctree,
            C::OpenScene,
            C::SaveScene,
            C::SaveSceneAs,
            C::Quit,
            C::Undo,
            C::Redo,
            C::DeleteSelection,
            C::AssignLastClass,
            C::NewClassFromSelection,
            C::ResetTransform,
            C::ResetClip,
            C::SelectAll,
            C::InvertSelection,
            C::ClearSelection,
            C::FitSelected,
            C::FitAll,
            C::ViewFront,
            C::ViewSide,
            C::ViewTop,
            C::ToggleProjection,
            C::ToggleEdl,
            C::NewClass,
            C::RestoreAllDeleted,
            C::FiltersGuide,
            C::CommandPalette,
            C::KeyboardShortcuts,
            C::ExportLas,
            C::ExportReport,
            C::Tool(Tool::Navigate),
            C::Tool(Tool::Transform),
            C::TransformMode(TransformMode::Move),
            C::TransformMode(TransformMode::Rotate),
            C::Tool(Tool::Clip),
            C::Tool(Tool::Inspect),
            C::Tool(Tool::Measure),
            C::Tool(Tool::Lasso),
            C::Tool(Tool::Plane),
            C::Tool(Tool::AlignPairs),
            C::Tool(Tool::Register),
            C::TogglePanelIcons,
            C::ResetLayout,
        ];
        let mut listed: Vec<Command> = MENUS
            .iter()
            .flat_map(|menu| menu.items)
            .filter_map(|item| match item {
                MenuItem::Command(command) => Some(*command),
                _ => None,
            })
            .collect();
        let diagnostics = MENUS
            .iter()
            .flat_map(|menu| menu.items)
            .filter(|item| matches!(item, MenuItem::Diagnostics))
            .count();
        assert_eq!(diagnostics, 1);
        listed.extend([C::ToggleDebugMode, C::OpenLogFolder]);
        let all: Vec<Command> = all
            .into_iter()
            .chain([C::ToggleDebugMode, C::OpenLogFolder])
            .collect();
        for &command in &all {
            assert_eq!(
                listed.iter().filter(|c| **c == command).count(),
                1,
                "{command:?}"
            );
        }
        assert_eq!(listed.len(), all.len());
    }

    #[test]
    fn export_commands_sit_in_the_file_menu() {
        assert_eq!(Command::ExportLas.label(), "Export LAS/LAZ…");
        assert_eq!(Command::ExportReport.label(), "Export processing report…");
        assert_eq!(Command::ExportLas.shortcut_text(), Some("Ctrl E"));
        let file: Vec<Command> = MENUS[0]
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Command(command) => Some(*command),
                _ => None,
            })
            .collect();
        let at = |command| file.iter().position(|c| *c == command).unwrap();
        assert!(at(C::SaveSceneAs) < at(C::ExportLas));
        assert_eq!(at(C::ExportLas) + 1, at(C::ExportReport));
        assert_eq!(at(C::ExportReport) + 1, at(C::Quit));
    }

    #[test]
    fn sheet_lists_every_shortcut() {
        let rows = sheet_rows();
        for &command in KEYED {
            let key = command.shortcut_text().unwrap();
            assert!(
                rows.contains(&(command.label(), key)),
                "{command:?} missing from the sheet"
            );
        }
        assert!(rows.iter().any(|(_, key)| *key == "Esc"));
    }
}
