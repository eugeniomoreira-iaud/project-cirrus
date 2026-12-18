//! The command registry: every action a menu, shortcut or button can run.
//! `NebulaApp::run_command` is the single place that runs them.

use crate::icons;
use eframe::egui::{Key, KeyboardShortcut, Modifiers};
use nebula_core::edits::FILTERS;
use nebula_render::ColorMode;

use crate::app::{Panel, Tool};
use crate::handles::TransformMode;
use crate::measurements::MeasureKind;

/// The name of egui's `COMMAND` modifier on this platform. Every shortcut here
/// binds `Modifiers::COMMAND`, which is Cmd on macOS and Ctrl elsewhere, so the
/// label has to follow the platform too.
pub const COMMAND_KEY: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

/// `COMMAND_KEY` joined to a key, as a `&'static str`.
macro_rules! command_key {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("Cmd ", $key)
        } else {
            concat!("Ctrl ", $key)
        }
    };
}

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
    ExportSection,
    ExportOrtho,
    ExportReport,
    RenderStill,
    RenderPath,
    Quit,
    Undo,
    Redo,
    DeleteSelection,
    CloneCloud,
    MergeClouds,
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
    SplitByClass,
    RestoreAllDeleted,
    Filter(FilterKind),
    FiltersGuide,
    CloudToCloud,
    M3c2,
    FlatnessVerticality,
    DetectPlanes,
    SegmentPlanes,
    FindClutter,
    GeometricFeatures,
    ThinOverlaps,
    CommandPalette,
    KeyboardShortcuts,
    Tool(Tool),
    /// Opens the Transform tool with its arrows or rings.
    TransformMode(TransformMode),
    /// Opens the Measure tool in one of its modes.
    MeasureMode(MeasureKind),
    ToggleDebugMode,
    OpenLogFolder,
    CheckUpdates,
    /// Closes an open panel, else opens it.
    TogglePanel(Panel),
    TogglePanelIcons,
    ResetLayout,
    ExportContours,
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
            Self::ExportSection => "Export section…".into(),
            Self::ExportOrtho => "Export orthophoto…".into(),
            Self::ExportReport => "Export processing report…".into(),
            Self::ExportContours => "Export contours…".into(),
            Self::RenderStill => "Render still…".into(),
            Self::RenderPath => "Render path…".into(),
            Self::Quit => "Quit".into(),
            Self::Undo => "Undo".into(),
            Self::Redo => "Redo".into(),
            Self::DeleteSelection => "Delete selection".into(),
            Self::CloneCloud => "Clone".into(),
            Self::MergeClouds => "Merge clouds…".into(),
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
            Self::SplitByClass => "Split by class…".into(),
            Self::RestoreAllDeleted => "Restore all deleted".into(),
            Self::Filter(kind) => format!("{}…", FILTERS[kind].name),
            Self::FiltersGuide => "Filters guide…".into(),
            Self::CloudToCloud => "Cloud-to-cloud distance…".into(),
            Self::M3c2 => "M3C2 distance…".into(),
            Self::FlatnessVerticality => "Flatness and verticality".into(),
            Self::DetectPlanes => "Detect planes…".into(),
            Self::SegmentPlanes => "Segment planes…".into(),
            Self::FindClutter => "Find clutter…".into(),
            Self::GeometricFeatures => "Geometric features…".into(),
            Self::ThinOverlaps => "Thin overlaps…".into(),
            Self::CommandPalette => "Command palette".into(),
            Self::KeyboardShortcuts => "Keyboard shortcuts".into(),
            Self::Tool(tool) => match tool {
                Tool::Navigate => "Navigate",
                Tool::Transform => "Transform",
                Tool::Clip => "Clip box",
                Tool::Section => "Section",
                Tool::Inspect => "Inspect",
                Tool::Measure => "Measure",
                Tool::Lasso => "Lasso select",
                Tool::Plane => "Plane",
                Tool::AlignPairs => "Align by pairs",
                Tool::Register => "Fine align (ICP)",
                Tool::Georeference => "Georeference",
                Tool::Render => "Render",
            }
            .into(),
            Self::TransformMode(TransformMode::Move) => "Move".into(),
            Self::TransformMode(TransformMode::Rotate) => "Rotate".into(),
            Self::MeasureMode(MeasureKind::Distance) => "Distance".into(),
            Self::MeasureMode(MeasureKind::Polyline) => "Polyline".into(),
            Self::MeasureMode(MeasureKind::Area) => "Area".into(),
            Self::MeasureMode(MeasureKind::Height) => "Height".into(),
            Self::ToggleDebugMode => "Debug mode".into(),
            Self::OpenLogFolder => "Open log folder".into(),
            Self::CheckUpdates => "Check for updates…".into(),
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
            Self::Tool(Tool::Section) => (Modifiers::NONE, Key::S),
            Self::Tool(Tool::Inspect) => (Modifiers::NONE, Key::I),
            Self::Tool(Tool::Measure) => (Modifiers::NONE, Key::M),
            Self::Tool(Tool::Lasso) => (Modifiers::NONE, Key::L),
            Self::Tool(Tool::Plane) => (Modifiers::NONE, Key::P),
            Self::Tool(Tool::AlignPairs) => (Modifiers::NONE, Key::R),
            _ => return None,
        };
        Some(KeyboardShortcut::new(modifiers, key))
    }

    /// The design-system spelling of the key, for menus and tooltips.
    pub fn shortcut_text(self) -> Option<&'static str> {
        Some(match self {
            Self::OpenCloud => command_key!("O"),
            Self::SaveScene => command_key!("S"),
            Self::SaveSceneAs => command_key!("Shift S"),
            Self::ExportLas => command_key!("E"),
            Self::Quit => command_key!("Q"),
            Self::CommandPalette => command_key!("K"),
            Self::KeyboardShortcuts => command_key!("/"),
            Self::Undo => command_key!("Z"),
            Self::Redo => command_key!("Y"),
            Self::DeleteSelection => "Del",
            Self::AssignLastClass => "Enter",
            Self::SelectAll => command_key!("A"),
            Self::InvertSelection => command_key!("I"),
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
            Self::Tool(Tool::Section) => "S",
            Self::Tool(Tool::Inspect) => "I",
            Self::Tool(Tool::Measure) => "M",
            Self::Tool(Tool::Lasso) => "L",
            Self::Tool(Tool::Plane) => "P",
            Self::Tool(Tool::AlignPairs) => "R",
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
            Self::ExportSection => icons::BLUEPRINT,
            Self::ExportOrtho => icons::IMAGE_SQUARE,
            Self::ExportReport => icons::FILE_TEXT,
            Self::ExportContours => icons::MOUNTAINS,
            Self::RenderStill => icons::CAMERA,
            Self::RenderPath => icons::FILM_STRIP,
            Self::Undo => icons::ARROW_U_UP_LEFT,
            Self::Redo => icons::ARROW_U_UP_RIGHT,
            Self::OpenLogFolder => icons::FOLDER_OPEN,
            Self::CommandPalette => icons::MAGNIFYING_GLASS,
            Self::KeyboardShortcuts => icons::KEYBOARD,
            Self::CloudToCloud | Self::M3c2 => icons::CLOUD_DISTANCE,
            Self::FlatnessVerticality => icons::LEVEL,
            Self::DetectPlanes => icons::POLYGON,
            Self::SegmentPlanes => icons::BUILDINGS,
            Self::FindClutter => icons::BROOM,
            Self::GeometricFeatures => icons::SHAPES,
            Self::ThinOverlaps => icons::INTERSECT,
            Self::Tool(Tool::Navigate) => icons::HAND,
            Self::Tool(Tool::Transform) => icons::ARROWS_OUT_CARDINAL,
            Self::TransformMode(TransformMode::Move) => icons::ARROWS_OUT_CARDINAL,
            Self::TransformMode(TransformMode::Rotate) => icons::ARROW_CLOCKWISE,
            Self::MeasureMode(MeasureKind::Distance) => icons::RULER,
            Self::MeasureMode(MeasureKind::Polyline) => icons::LINE_SEGMENTS,
            Self::MeasureMode(MeasureKind::Area) => icons::POLYGON,
            Self::MeasureMode(MeasureKind::Height) => icons::ARROWS_VERTICAL,
            Self::Tool(Tool::Clip) => icons::CUBE_TRANSPARENT,
            Self::Tool(Tool::Section) => icons::SECTION,
            Self::Tool(Tool::Inspect) => icons::INFO,
            Self::Tool(Tool::Measure) => icons::RULER,
            Self::Tool(Tool::Lasso) => icons::LASSO,
            Self::Tool(Tool::Plane) => icons::PARALLELOGRAM,
            Self::Tool(Tool::AlignPairs) => icons::CROSSHAIR,
            Self::Tool(Tool::Register) => icons::MAGNET,
            Self::Tool(Tool::Georeference) => icons::MAP_PIN_AREA,
            Self::Tool(Tool::Render) => icons::CAMERA,
            Self::Filter(0) => icons::FUNNEL,
            Self::Filter(1) => icons::CIRCLE_DASHED,
            Self::Filter(2) => icons::CIRCLES_THREE,
            Self::Filter(3) => icons::MOUNTAINS,
            Self::Filter(4) => icons::HEIGHT_ABOVE_GROUND,
            Self::Filter(5) => icons::TREE,
            Self::CloneCloud => icons::COPY,
            Self::MergeClouds => icons::ARROWS_MERGE,
            Self::AssignLastClass => icons::TAG,
            Self::RestoreAllDeleted => icons::ARROW_COUNTER_CLOCKWISE,
            Self::FitSelected => icons::FRAME_CORNERS,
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
    Command::Tool(Tool::Section),
    Command::Tool(Tool::Inspect),
    Command::Tool(Tool::Measure),
    Command::Tool(Tool::Lasso),
    Command::Tool(Tool::Plane),
    Command::Tool(Tool::AlignPairs),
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
            I(C::ExportSection),
            I(C::ExportOrtho),
            I(C::ExportReport),
            I(C::ExportContours),
            S,
            I(C::RenderStill),
            I(C::RenderPath),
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
            I(C::CloneCloud),
            I(C::MergeClouds),
            S,
            I(C::AssignLastClass),
            MenuItem::Classes,
            I(C::NewClassFromSelection),
            S,
            I(C::ThinOverlaps),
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
        items: &[I(C::NewClass), I(C::SplitByClass), I(C::RestoreAllDeleted)],
    },
    Menu {
        title: "Filters",
        items: &[MenuItem::Filters],
    },
    Menu {
        title: "Analyse",
        items: &[
            I(C::CloudToCloud),
            I(C::M3c2),
            I(C::FlatnessVerticality),
            I(C::DetectPlanes),
            I(C::SegmentPlanes),
            I(C::FindClutter),
            I(C::GeometricFeatures),
        ],
    },
    Menu {
        title: "Tools",
        items: &[
            I(C::Tool(Tool::Navigate)),
            S,
            I(C::Tool(Tool::Lasso)),
            I(C::Tool(Tool::Plane)),
            S,
            I(C::Tool(Tool::Clip)),
            I(C::Tool(Tool::Section)),
            S,
            I(C::Tool(Tool::Transform)),
            I(C::TransformMode(TransformMode::Move)),
            I(C::TransformMode(TransformMode::Rotate)),
            S,
            I(C::Tool(Tool::Measure)),
            I(C::MeasureMode(MeasureKind::Distance)),
            I(C::MeasureMode(MeasureKind::Polyline)),
            I(C::MeasureMode(MeasureKind::Area)),
            I(C::MeasureMode(MeasureKind::Height)),
            I(C::Tool(Tool::Inspect)),
            S,
            I(C::Tool(Tool::AlignPairs)),
            I(C::Tool(Tool::Register)),
            I(C::Tool(Tool::Georeference)),
            I(C::Tool(Tool::Render)),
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
            I(C::CheckUpdates),
            MenuItem::Diagnostics,
        ],
    },
];

/// The keyboard sheet: label and key of every menu command that has a key, in menu order,
/// then the Shift cycling rows.
pub fn sheet_rows() -> Vec<(String, &'static str)> {
    MENUS
        .iter()
        .flat_map(|menu| menu.items)
        .filter_map(|item| match item {
            MenuItem::Command(command) => Some((command.label(), command.shortcut_text()?)),
            _ => None,
        })
        .chain(
            RAIL_GROUPS
                .iter()
                .filter_map(|(group, _)| group.cycle_text())
                .map(|(label, key)| (label.to_owned(), key)),
        )
        .collect()
}

/// A button on the tool rail; its members share it and one of them is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RailGroup {
    Navigate,
    Select,
    Clip,
    Transform,
    Measure,
    Register,
    Filters,
    Classify,
    Export,
    Render,
}

impl RailGroup {
    pub fn id(self) -> &'static str {
        match self {
            Self::Navigate => "navigate",
            Self::Select => "select",
            Self::Clip => "clip",
            Self::Transform => "transform",
            Self::Measure => "measure",
            Self::Register => "register",
            Self::Filters => "filters",
            Self::Classify => "classify",
            Self::Export => "export",
            Self::Render => "render",
        }
    }

    /// Tool groups hold modal tools; the others hold one-shot commands.
    pub fn is_tool(self) -> bool {
        !matches!(self, Self::Filters | Self::Classify | Self::Export)
    }

    /// Shift plus any of these keys runs the group's next member.
    pub fn cycle_keys(self) -> &'static [Key] {
        match self {
            Self::Select => &[Key::L, Key::P],
            Self::Clip => &[Key::C, Key::S],
            Self::Transform => &[Key::T],
            Self::Measure => &[Key::M, Key::I],
            Self::Register => &[Key::R],
            _ => &[],
        }
    }

    /// The keyboard sheet's row for the cycling keys: label and key.
    pub fn cycle_text(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::Select => ("Next Select tool", "Shift L"),
            Self::Clip => ("Next Clip tool", "Shift C"),
            Self::Transform => ("Next Transform tool", "Shift T"),
            Self::Measure => ("Next Measure tool", "Shift M"),
            Self::Register => ("Next Register tool", "Shift R"),
            _ => return None,
        })
    }
}

/// The rail's groups top to bottom, each with its members in flyout order.
pub const RAIL_GROUPS: &[(RailGroup, &[Command])] = &[
    (RailGroup::Navigate, &[C::Tool(Tool::Navigate)]),
    (
        RailGroup::Select,
        &[C::Tool(Tool::Lasso), C::Tool(Tool::Plane)],
    ),
    (
        RailGroup::Clip,
        &[C::Tool(Tool::Clip), C::Tool(Tool::Section)],
    ),
    (
        RailGroup::Transform,
        &[
            C::TransformMode(TransformMode::Move),
            C::TransformMode(TransformMode::Rotate),
        ],
    ),
    (
        RailGroup::Measure,
        &[
            C::MeasureMode(MeasureKind::Distance),
            C::MeasureMode(MeasureKind::Polyline),
            C::MeasureMode(MeasureKind::Area),
            C::MeasureMode(MeasureKind::Height),
            C::Tool(Tool::Inspect),
        ],
    ),
    (
        RailGroup::Register,
        &[
            C::Tool(Tool::AlignPairs),
            C::Tool(Tool::Register),
            C::Tool(Tool::Georeference),
        ],
    ),
    (
        RailGroup::Filters,
        &[C::Filter(0), C::Filter(1), C::Filter(2)],
    ),
    (
        RailGroup::Classify,
        &[C::AssignLastClass, C::RestoreAllDeleted],
    ),
    (
        RailGroup::Export,
        &[
            C::ExportLas,
            C::ExportSection,
            C::ExportOrtho,
            C::ExportReport,
        ],
    ),
    (RailGroup::Render, &[C::Tool(Tool::Render)]),
];

/// Each group's first member, as a fresh layout shows it.
pub fn default_shown() -> std::collections::HashMap<RailGroup, Command> {
    RAIL_GROUPS
        .iter()
        .map(|(group, members)| (*group, members[0]))
        .collect()
}

/// The stable id of a rail member, for the layout file.
pub fn member_id(command: Command) -> Option<&'static str> {
    Some(match command {
        C::Tool(Tool::Navigate) => "navigate",
        C::Tool(Tool::Lasso) => "lasso",
        C::Tool(Tool::Plane) => "plane",
        C::Tool(Tool::Clip) => "clip_box",
        C::Tool(Tool::Section) => "section",
        C::TransformMode(TransformMode::Move) => "move",
        C::TransformMode(TransformMode::Rotate) => "rotate",
        C::MeasureMode(MeasureKind::Distance) => "distance",
        C::MeasureMode(MeasureKind::Polyline) => "polyline",
        C::MeasureMode(MeasureKind::Area) => "area",
        C::MeasureMode(MeasureKind::Height) => "height",
        C::Tool(Tool::Inspect) => "inspect_point",
        C::Tool(Tool::AlignPairs) => "align_pairs",
        C::Tool(Tool::Register) => "fine_align",
        C::Tool(Tool::Georeference) => "georeference",
        C::Filter(0) => "statistical_outlier",
        C::Filter(1) => "radius_outlier",
        C::Filter(2) => "small_cluster",
        C::AssignLastClass => "assign_last_class",
        C::RestoreAllDeleted => "restore_all_deleted",
        C::ExportLas => "export_las",
        C::ExportSection => "export_section",
        C::ExportOrtho => "export_ortho",
        C::ExportReport => "export_report",
        C::Tool(Tool::Render) => "render",
        C::RenderStill => "render_still",
        C::RenderPath => "render_path",
        _ => return None,
    })
}

pub fn member_by_id(id: &str) -> Option<Command> {
    RAIL_GROUPS
        .iter()
        .flat_map(|(_, members)| members.iter().copied())
        .find(|command| member_id(*command) == Some(id))
}

pub fn group_of(command: Command) -> Option<RailGroup> {
    RAIL_GROUPS
        .iter()
        .find(|(_, members)| members.contains(&command))
        .map(|(group, _)| *group)
}

/// The member after `shown`, wrapping and skipping disabled ones; `shown` when none other is enabled.
pub fn next_in_group(
    members: &[Command],
    shown: Command,
    enabled: impl Fn(Command) -> bool,
) -> Command {
    let start = members.iter().position(|c| *c == shown).unwrap_or(0);
    (1..=members.len())
        .map(|step| members[(start + step) % members.len()])
        .find(|command| enabled(*command))
        .unwrap_or(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spelled(shortcut: KeyboardShortcut) -> String {
        let mut parts = Vec::new();
        if shortcut.modifiers.command {
            parts.push(COMMAND_KEY);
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
    fn render_tool_is_on_the_rail() {
        assert!(RAIL_GROUPS.iter().any(|(group, members)| {
            *group == RailGroup::Render && *members == [C::Tool(Tool::Render)]
        }));
        assert!(RailGroup::Render.is_tool());
        assert_eq!(Command::Tool(Tool::Render).shortcut(), None);
    }

    #[test]
    fn shortcut_text_matches_shortcut() {
        for &command in KEYED {
            let shortcut = command.shortcut().unwrap();
            assert_eq!(command.shortcut_text(), Some(spelled(shortcut).as_str()));
        }
        assert_eq!(
            Command::OpenCloud.shortcut_text(),
            Some(format!("{COMMAND_KEY} O").as_str())
        );
        assert_eq!(
            Command::SaveSceneAs.shortcut_text(),
            Some(format!("{COMMAND_KEY} Shift S").as_str())
        );
        assert_eq!(Command::FitAll.shortcut_text(), Some("Shift F"));
        assert_eq!(Command::DeleteSelection.shortcut_text(), Some("Del"));
        assert_eq!(Command::Tool(Tool::Navigate).shortcut(), None);
        assert_eq!(Command::Tool(Tool::Register).shortcut(), None);
        assert_eq!(Command::Tool(Tool::Register).shortcut_text(), None);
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
            C::RenderStill => 43,
            C::RenderPath => 44,
            C::ExportSection => 41,
            C::ExportOrtho => 42,
            C::TransformMode(_) => 36,
            C::MeasureMode(_) => 40,
            C::TogglePanel(_) => 37,
            C::TogglePanelIcons => 38,
            C::ResetLayout => 39,
            C::CloudToCloud => 45,
            C::M3c2 => 46,
            C::FlatnessVerticality => 47,
            C::DetectPlanes => 48,
            C::ThinOverlaps => 49,
            C::SegmentPlanes => 50,
            C::ExportContours => 51,
            C::CheckUpdates => 52,
            C::GeometricFeatures => 53,
            C::CloneCloud => 54,
            C::SplitByClass => 55,
            C::MergeClouds => 56,
            C::FindClutter => 57,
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
            C::CloneCloud,
            C::MergeClouds,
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
            C::SplitByClass,
            C::RestoreAllDeleted,
            C::Filter(0),
            C::FiltersGuide,
            C::CloudToCloud,
            C::M3c2,
            C::FlatnessVerticality,
            C::DetectPlanes,
            C::SegmentPlanes,
            C::FindClutter,
            C::GeometricFeatures,
            C::ThinOverlaps,
            C::CommandPalette,
            C::KeyboardShortcuts,
            C::ExportLas,
            C::ExportSection,
            C::ExportOrtho,
            C::ExportReport,
            C::RenderStill,
            C::RenderPath,
            C::ToggleDebugMode,
            C::OpenLogFolder,
            C::TransformMode(TransformMode::Move),
            C::TransformMode(TransformMode::Rotate),
            C::MeasureMode(MeasureKind::Area),
            C::TogglePanel(Panel::History),
            C::TogglePanelIcons,
            C::ResetLayout,
            C::CheckUpdates,
        ];
        let tools = [
            Tool::Navigate,
            Tool::Transform,
            Tool::Clip,
            Tool::Section,
            Tool::Inspect,
            Tool::Measure,
            Tool::Lasso,
            Tool::Plane,
            Tool::AlignPairs,
            Tool::Register,
            Tool::Georeference,
            Tool::Render,
        ];
        let mut seen = std::collections::HashSet::new();
        for command in all.into_iter().chain(tools.map(C::Tool)) {
            seen.insert(variant_index(command));
            if command.shortcut().is_some() {
                assert!(KEYED.contains(&command), "{command:?} missing from KEYED");
            }
        }
        assert_eq!(seen.len(), 57);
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
            C::CloneCloud,
            C::MergeClouds,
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
            C::SplitByClass,
            C::RestoreAllDeleted,
            C::FiltersGuide,
            C::CloudToCloud,
            C::M3c2,
            C::FlatnessVerticality,
            C::DetectPlanes,
            C::SegmentPlanes,
            C::FindClutter,
            C::GeometricFeatures,
            C::ThinOverlaps,
            C::CommandPalette,
            C::KeyboardShortcuts,
            C::ExportLas,
            C::ExportSection,
            C::ExportOrtho,
            C::ExportReport,
            C::ExportContours,
            C::RenderStill,
            C::RenderPath,
            C::Tool(Tool::Navigate),
            C::Tool(Tool::Transform),
            C::TransformMode(TransformMode::Move),
            C::TransformMode(TransformMode::Rotate),
            C::Tool(Tool::Clip),
            C::Tool(Tool::Section),
            C::Tool(Tool::Inspect),
            C::Tool(Tool::Measure),
            C::MeasureMode(MeasureKind::Distance),
            C::MeasureMode(MeasureKind::Polyline),
            C::MeasureMode(MeasureKind::Area),
            C::MeasureMode(MeasureKind::Height),
            C::Tool(Tool::Lasso),
            C::Tool(Tool::Plane),
            C::Tool(Tool::AlignPairs),
            C::Tool(Tool::Register),
            C::Tool(Tool::Georeference),
            C::Tool(Tool::Render),
            C::TogglePanelIcons,
            C::ResetLayout,
            C::CheckUpdates,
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
        assert_eq!(Command::ExportSection.label(), "Export section…");
        assert_eq!(Command::ExportOrtho.label(), "Export orthophoto…");
        assert_eq!(Command::ExportReport.label(), "Export processing report…");
        assert_eq!(
            Command::ExportLas.shortcut_text(),
            Some(format!("{COMMAND_KEY} E").as_str())
        );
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
        assert_eq!(at(C::ExportLas) + 1, at(C::ExportSection));
        assert_eq!(at(C::ExportLas) + 2, at(C::ExportOrtho));
        assert_eq!(at(C::ExportLas) + 3, at(C::ExportReport));
        assert_eq!(at(C::ExportReport) + 1, at(C::ExportContours));
        assert_eq!(at(C::ExportContours) + 1, at(C::RenderStill));
        assert_eq!(at(C::RenderStill) + 1, at(C::RenderPath));
        assert_eq!(at(C::RenderPath) + 1, at(C::Quit));
    }

    #[test]
    fn render_still_is_in_the_file_menu() {
        assert_eq!(Command::RenderStill.label(), "Render still…");
        let file = MENUS[0].items;
        let at = |command| {
            file.iter()
                .position(|item| matches!(item, MenuItem::Command(c) if *c == command))
                .unwrap()
        };
        assert!(at(C::ExportReport) < at(C::RenderStill));
        assert_eq!(member_id(C::RenderStill), Some("render_still"));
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
        for (label, key) in [
            ("Next Select tool", "Shift L"),
            ("Next Transform tool", "Shift T"),
            ("Next Measure tool", "Shift M"),
            ("Next Register tool", "Shift R"),
        ] {
            assert!(rows.contains(&(label.to_owned(), key)), "{label}");
        }
    }

    fn members() -> impl Iterator<Item = Command> {
        RAIL_GROUPS
            .iter()
            .flat_map(|(_, members)| members.iter().copied())
    }

    #[test]
    fn rail_members_have_icons_labels_and_ids() {
        let mut ids = std::collections::HashSet::new();
        for command in members() {
            assert!(command.icon().is_some(), "{command:?}");
            assert!(!command.label().is_empty(), "{command:?}");
            let id = member_id(command).unwrap();
            assert!(ids.insert(id), "{id}");
            assert_eq!(member_by_id(id), Some(command));
        }
        let groups: std::collections::HashSet<_> =
            RAIL_GROUPS.iter().map(|(group, _)| group.id()).collect();
        assert_eq!(groups.len(), RAIL_GROUPS.len());
    }

    #[test]
    fn rail_members_are_in_menus_once() {
        let listed: Vec<Command> = MENUS
            .iter()
            .flat_map(|menu| menu.items)
            .flat_map(|item| match item {
                MenuItem::Command(command) => vec![*command],
                MenuItem::Filters => filter_commands().collect(),
                _ => Vec::new(),
            })
            .collect();
        for command in members() {
            assert_eq!(
                listed.iter().filter(|c| **c == command).count(),
                1,
                "{command:?}"
            );
            let groups = RAIL_GROUPS
                .iter()
                .filter(|(_, members)| members.contains(&command))
                .count();
            assert_eq!(groups, 1, "{command:?}");
            assert!(group_of(command).is_some());
        }
    }

    #[test]
    fn icons_are_unique_across_rail_view_bar_and_window() {
        let mut all: Vec<&str> = members().map(|c| c.icon().unwrap()).collect();
        all.extend([
            icons::FRAME_CORNERS,
            icons::CORNERS_OUT,
            icons::PERSPECTIVE,
            icons::SQUARE,
            icons::CIRCLE_HALF,
            icons::PALETTE,
        ]);
        // Only the Window menu's panels; Fine align's panel shares MAGNET with its tool.
        all.extend(Panel::MENU.map(|panel| C::TogglePanel(panel).icon().unwrap()));
        all.push(C::TogglePanelIcons.icon().unwrap());
        for (index, a) in all.iter().enumerate() {
            assert!(!all[index + 1..].contains(a), "{a:?} twice");
        }
    }

    #[test]
    fn analyse_menu_follows_filters() {
        let titles: Vec<&str> = MENUS.iter().map(|menu| menu.title).collect();
        let at = titles.iter().position(|t| *t == "Filters").unwrap();
        assert_eq!(titles[at + 1], "Analyse");
        assert!(matches!(
            MENUS[at + 1].items,
            [
                MenuItem::Command(C::CloudToCloud),
                MenuItem::Command(C::M3c2),
                MenuItem::Command(C::FlatnessVerticality),
                MenuItem::Command(C::DetectPlanes),
                MenuItem::Command(C::SegmentPlanes),
                MenuItem::Command(C::FindClutter),
                MenuItem::Command(C::GeometricFeatures)
            ]
        ));
        assert_eq!(C::CloudToCloud.label(), "Cloud-to-cloud distance…");
        assert_eq!(C::M3c2.label(), "M3C2 distance…");
        assert_eq!(C::DetectPlanes.label(), "Detect planes…");
        assert_eq!(C::SegmentPlanes.label(), "Segment planes…");
        assert_eq!(C::FindClutter.label(), "Find clutter…");
        assert_eq!(C::GeometricFeatures.label(), "Geometric features…");
    }

    #[test]
    fn edit_menu_lists_thin_overlaps() {
        let edit = MENUS.iter().find(|menu| menu.title == "Edit").unwrap();
        let at = edit
            .items
            .iter()
            .position(|item| matches!(item, MenuItem::Command(C::NewClassFromSelection)))
            .unwrap();
        assert!(matches!(
            edit.items[at + 1..at + 4],
            [
                MenuItem::Separator,
                MenuItem::Command(C::ThinOverlaps),
                MenuItem::Separator
            ]
        ));
        assert_eq!(C::ThinOverlaps.label(), "Thin overlaps…");
    }

    #[test]
    fn next_in_group_wraps_and_skips_disabled() {
        let [a, b, c] = [C::Filter(0), C::Filter(1), C::Filter(2)];
        let group = [a, b, c];
        assert_eq!(next_in_group(&group, c, |_| true), a);
        assert_eq!(next_in_group(&group, a, |x| x != b), c);
        assert_eq!(next_in_group(&group, a, |x| x == a), a);
        let register = RAIL_GROUPS
            .iter()
            .find(|(group, _)| *group == RailGroup::Register)
            .unwrap()
            .1;
        assert_eq!(
            next_in_group(register, C::Tool(Tool::AlignPairs), |_| true),
            C::Tool(Tool::Register)
        );
    }
}
