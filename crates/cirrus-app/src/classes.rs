//! The scene's class table: names, colors, visibility and export flags per
//! class index, shared by every cloud in the scene. Indices 0-255 are LAS
//! classification codes; 256 and up are deletion classes made by edit layers.

use cirrus_render::ClassStyle;

/// Lowest code a user class may take; 8-63 stay free for source codes.
const FIRST_USER_CODE: u8 = 64;
const GREY: [u8; 3] = [170; 3];
/// First class index past the LAS codes, where deletion classes start.
pub(crate) const FIRST_DELETION_INDEX: u32 = 256;
/// Colors for source codes without a dedicated one, picked by code.
const FALLBACK_COLORS: [[u8; 3]; 6] = [
    [230, 159, 0],
    [86, 180, 233],
    [204, 121, 167],
    [240, 228, 66],
    [0, 158, 115],
    [213, 94, 0],
];

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(from = "ClassEntryFile")]
pub struct ClassEntry {
    /// Palette index: the LAS code for source and user classes, 256 and up
    /// for deletion classes.
    pub index: u32,
    /// LAS code written on export; `None` for deletion classes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<u8>,
    pub name: String,
    pub color: [u8; 3],
    pub visible: bool,
    pub export: bool,
    pub user: bool,
    /// Drawn highlighted; only the pending selection's class. Never saved.
    #[serde(skip)]
    pub highlight: bool,
}

/// A saved entry: scene format 2 has only `code`, format 3 adds `index`.
#[derive(serde::Deserialize)]
struct ClassEntryFile {
    index: Option<u32>,
    code: Option<u8>,
    name: String,
    color: [u8; 3],
    visible: bool,
    export: bool,
    user: bool,
}

impl From<ClassEntryFile> for ClassEntry {
    fn from(file: ClassEntryFile) -> Self {
        Self {
            index: file.index.or(file.code.map(u32::from)).unwrap_or(0),
            code: file.code,
            name: file.name,
            color: file.color,
            visible: file.visible,
            export: file.export,
            user: file.user,
            highlight: false,
        }
    }
}

/// Entries ordered by index; empty until clouds register their classes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassTable {
    entries: Vec<ClassEntry>,
}

/// LAS 1.4 R15 class names for 0-22, `Class N` for every other code.
pub fn las_class_name(code: u8) -> String {
    match code {
        0 => "Never classified",
        1 => "Unclassified",
        2 => "Ground",
        3 => "Low Vegetation",
        4 => "Medium Vegetation",
        5 => "High Vegetation",
        6 => "Building",
        7 => "Low Noise",
        8 | 12 => "Reserved",
        9 => "Water",
        10 => "Rail",
        11 => "Road Surface",
        13 => "Wire - Guard (Shield)",
        14 => "Wire - Conductor (Phase)",
        15 => "Transmission Tower",
        16 => "Wire-structure Connector",
        17 => "Bridge Deck",
        18 => "High Noise",
        19 => "Overhead Structure",
        20 => "Ignored Ground",
        21 => "Snow",
        22 => "Temporary Structures",
        _ => return format!("Class {code}"),
    }
    .to_owned()
}

fn default_color(code: u8) -> [u8; 3] {
    match code {
        0 | 1 => GREY,
        2 => [176, 132, 84],
        3 => [140, 214, 106],
        4 => [72, 180, 72],
        5 => [20, 120, 40],
        6 => [222, 76, 64],
        7 => [230, 60, 200],
        9 => [60, 140, 230],
        18 => [150, 60, 230],
        _ => FALLBACK_COLORS[usize::from(code) % FALLBACK_COLORS.len()],
    }
}

fn source_entry(code: u8) -> ClassEntry {
    ClassEntry {
        index: u32::from(code),
        code: Some(code),
        name: las_class_name(code),
        color: default_color(code),
        visible: true,
        export: true,
        user: false,
        highlight: false,
    }
}

impl ClassTable {
    /// A table holding exactly `entries`.
    pub fn from_entries(entries: impl IntoIterator<Item = ClassEntry>) -> Self {
        let mut entries: Vec<_> = entries.into_iter().collect();
        entries.sort_by_key(|entry| entry.index);
        Self { entries }
    }

    /// Adds an entry for every code present in a classification histogram
    /// that has none yet; existing entries stay as they are.
    pub fn register_histogram(&mut self, histogram: &[i64]) {
        for (code, _) in (0..=u8::MAX).zip(histogram).filter(|(_, n)| **n > 0) {
            if let Err(index) = self
                .entries
                .binary_search_by_key(&u32::from(code), |e| e.index)
            {
                self.entries.insert(index, source_entry(code));
            }
        }
    }

    /// Adds a user class under `code`, which must be free.
    pub fn add_class(&mut self, name: &str, code: u8, color: [u8; 3]) -> Result<(), String> {
        let position = match self
            .entries
            .binary_search_by_key(&u32::from(code), |e| e.index)
        {
            Ok(taken) => {
                return Err(format!(
                    "Code {code} is already used by {}.",
                    self.entries[taken].name
                ))
            }
            Err(position) => position,
        };
        self.entries.insert(
            position,
            ClassEntry {
                index: u32::from(code),
                code: Some(code),
                name: name.to_owned(),
                color,
                visible: true,
                export: true,
                user: true,
                highlight: false,
            },
        );
        Ok(())
    }

    /// Whether a user class can be deleted: not an edit target and no cloud
    /// holds points of it.
    pub fn removable(&self, index: u32, targeted: &[u32], in_data: &[u32]) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.index == index && entry.user)
            && !targeted.contains(&index)
            && !in_data.contains(&index)
    }

    pub fn entries(&self) -> impl Iterator<Item = &ClassEntry> {
        self.entries.iter()
    }

    pub fn entry_mut(&mut self, index: u32) -> Option<&mut ClassEntry> {
        self.entries.iter_mut().find(|entry| entry.index == index)
    }

    /// Adds a deletion class under the lowest free index from 256: hidden,
    /// not exported, with no LAS code.
    pub fn add_deletion(&mut self, name: String) -> u32 {
        let index = (FIRST_DELETION_INDEX..)
            .find(|index| self.entries.iter().all(|entry| entry.index != *index))
            .expect("free class index");
        let position = self.entries.partition_point(|entry| entry.index < index);
        self.entries.insert(
            position,
            ClassEntry {
                index,
                code: None,
                name,
                color: GREY,
                visible: false,
                export: false,
                user: false,
                highlight: false,
            },
        );
        index
    }

    pub fn remove(&mut self, index: u32) {
        self.entries.retain(|entry| entry.index != index);
    }

    /// The renderer palette, one style per index up to the highest entry and
    /// at least 256: absent indices are visible grey.
    pub fn styles(&self) -> Vec<ClassStyle> {
        let len = self
            .entries
            .last()
            .map_or(0, |entry| entry.index as usize + 1)
            .max(FIRST_DELETION_INDEX as usize);
        let mut styles = vec![
            ClassStyle {
                color: GREY,
                visible: true,
                highlight: false,
                fade: 1.0,
            };
            len
        ];
        for entry in &self.entries {
            styles[entry.index as usize] = ClassStyle {
                color: entry.color,
                visible: entry.visible,
                highlight: entry.highlight,
                fade: 1.0,
            };
        }
        styles
    }
}

/// The code and colour a new class named `name` should get: the standard
/// code when the name is a LAS 1.4 R15 name and that code is free, else the
/// lowest free code from 64; `None` when 64-255 are all taken.
pub fn suggest_class(name: &str, table: &ClassTable) -> Option<(u8, [u8; 3])> {
    let free = |code: &u8| table.entries().all(|entry| entry.index != u32::from(*code));
    let name = name.trim();
    (0..=22)
        .find(|code| las_class_name(*code).eq_ignore_ascii_case(name))
        .filter(free)
        .or_else(|| (FIRST_USER_CODE..=u8::MAX).find(free))
        .map(|code| (code, default_color(code)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(table: &ClassTable) -> Vec<u32> {
        table.entries().map(|entry| entry.index).collect()
    }

    fn histogram(codes: &[usize]) -> Vec<i64> {
        let mut bins = vec![0; 256];
        for code in codes {
            bins[*code] = 5;
        }
        bins
    }

    #[test]
    fn table_starts_empty_and_fills_from_data() {
        let mut table = ClassTable::default();
        assert!(codes(&table).is_empty());
        table.register_histogram(&histogram(&[0, 2]));
        assert_eq!(codes(&table), [0, 2]);
        let names: Vec<_> = table.entries().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["Never classified", "Ground"]);
    }

    #[test]
    fn histogram_registers_source_codes() {
        let mut table = ClassTable::default();
        table.register_histogram(&histogram(&[1, 2, 9, 40]));
        assert_eq!(codes(&table), [1, 2, 9, 40]);
        let names: Vec<_> = table
            .entries()
            .filter(|entry| matches!(entry.index, 9 | 40))
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["Water", "Class 40"]);
    }

    #[test]
    fn suggests_standard_codes() {
        let mut table = ClassTable::default();
        assert_eq!(suggest_class("ground", &table).map(|s| s.0), Some(2));
        assert_eq!(
            suggest_class(" High Vegetation ", &table).map(|s| s.0),
            Some(5)
        );
        assert_eq!(suggest_class("Facade", &table).map(|s| s.0), Some(64));
        table.register_histogram(&histogram(&[2]));
        assert_eq!(suggest_class("ground", &table).map(|s| s.0), Some(64));
        table.register_histogram(&vec![1; 256]);
        assert_eq!(suggest_class("Facade", &table), None);
    }

    #[test]
    fn taken_code_is_refused() {
        let mut table = ClassTable::default();
        table.register_histogram(&histogram(&[2]));
        assert_eq!(
            table.add_class("X", 2, [1, 2, 3]),
            Err("Code 2 is already used by Ground.".to_owned())
        );
        table.add_class("Rubble", 70, [1, 2, 3]).unwrap();
        let rubble = table.entries().find(|e| e.index == 70).unwrap();
        assert!(rubble.user && rubble.code == Some(70) && rubble.visible && rubble.export);
        assert_eq!(codes(&table), [2, 70]);
    }

    #[test]
    fn only_unused_user_classes_are_removable() {
        let mut table = ClassTable::default();
        table.register_histogram(&histogram(&[2]));
        table.add_class("Rubble", 70, [0; 3]).unwrap();
        assert!(table.removable(70, &[], &[]));
        assert!(!table.removable(70, &[70], &[]));
        assert!(!table.removable(70, &[], &[70]));
        assert!(!table.removable(2, &[], &[]));
    }

    #[test]
    fn styles_default_absent_indices_to_visible_grey() {
        let mut table = ClassTable::default();
        table.register_histogram(&histogram(&[1]));
        table.entry_mut(1).unwrap().visible = false;
        let styles = table.styles();
        assert!(!styles[1].visible);
        let grey = ClassStyle {
            color: GREY,
            visible: true,
            highlight: false,
            fade: 1.0,
        };
        assert_eq!((styles[0], styles[200]), (grey, grey));
    }

    #[test]
    fn deletion_classes_start_at_256() {
        let mut table = ClassTable::default();
        assert_eq!(table.add_deletion("Deleted — Lasso #1".to_owned()), 256);
        assert_eq!(table.add_deletion("Deleted — Plane #1".to_owned()), 257);
        for index in [256, 257] {
            let entry = table.entries().find(|e| e.index == index).unwrap();
            assert!(!entry.visible && !entry.export && entry.code.is_none());
        }
        table.remove(256);
        assert!(table.entries().all(|e| e.index != 256));
        assert_eq!(table.add_deletion("Deleted — Lasso #2".to_owned()), 256);
    }

    #[test]
    fn styles_cover_deletion_indices() {
        let mut table = ClassTable::default();
        assert_eq!(table.styles().len(), 256);
        table.add_deletion("Deleted — Lasso #1".to_owned());
        let styles = table.styles();
        assert_eq!(styles.len(), 257);
        assert!(!styles[256].visible);
    }

    #[test]
    fn entries_read_version_2_codes_and_write_indices() {
        let v2: ClassEntry = serde_json::from_str(
            r#"{"code":70,"name":"Rubble","color":[1,2,3],"visible":true,"export":true,"user":true}"#,
        )
        .unwrap();
        assert_eq!((v2.index, v2.code), (70, Some(70)));

        let mut table = ClassTable::default();
        let index = table.add_deletion("Deleted — Lasso #1".to_owned());
        let deleted = table.entries().find(|e| e.index == index).unwrap();
        let json = serde_json::to_value(deleted).unwrap();
        assert_eq!(json["index"], 256);
        assert!(json.get("code").is_none());
        let back: ClassEntry = serde_json::from_value(json).unwrap();
        assert_eq!(&back, deleted);
        let source = serde_json::to_value(&v2).unwrap();
        assert_eq!(
            (source["index"].clone(), source["code"].clone()),
            (70.into(), 70.into())
        );
    }

    #[test]
    fn saved_flags_survive_a_second_cloud() {
        let mut table = ClassTable::default();
        table.register_histogram(&histogram(&[2]));
        table.entry_mut(2).unwrap().visible = false;
        let mut table = ClassTable::from_entries(table.entries().cloned());
        table.register_histogram(&histogram(&[2, 6]));
        assert_eq!(codes(&table), [2, 6]);
        assert!(!table.entries().next().unwrap().visible);
    }
}
