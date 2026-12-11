//! The scene's class table: names, colors, visibility and export flags per
//! class index, shared by every cloud in the scene. Indices 0-255 are LAS
//! classification codes; 256 and up are deletion classes made by edit layers.

use cirrus_render::ClassStyle;

/// Lowest code a user class may take; 8-63 stay free for source codes.
const FIRST_USER_CODE: u8 = 64;
const UNCLASSIFIED: u8 = 1;
/// Source codes the converter keeps, always listed: Unclassified, Ground,
/// the three vegetation heights, Building, Low Noise and High Noise.
const STANDARD_CODES: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 18];
const GREY: [u8; 3] = [170; 3];
/// First class index past the LAS codes, where deletion classes start.
const FIRST_DELETION_INDEX: u32 = 256;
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

/// Entries ordered by index; index 0 never has an entry of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassTable {
    entries: Vec<ClassEntry>,
}

/// LAS 1.4 R15 class names for 0-22, `Class N` for every other code.
pub fn las_class_name(code: u8) -> String {
    match code {
        0 => "Created, never classified",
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
        1 => GREY,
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
    pub fn standard() -> Self {
        Self {
            entries: STANDARD_CODES.map(source_entry).to_vec(),
        }
    }

    /// The standard table with `entries` laid over it: a saved entry replaces
    /// the standard one of its index, the rest are added. Index 0 is dropped.
    pub fn from_entries(entries: impl IntoIterator<Item = ClassEntry>) -> Self {
        let mut table = Self::standard();
        for entry in entries.into_iter().filter(|entry| entry.index != 0) {
            match table
                .entries
                .binary_search_by_key(&entry.index, |e| e.index)
            {
                Ok(index) => table.entries[index] = entry,
                Err(index) => table.entries.insert(index, entry),
            }
        }
        table
    }

    /// Adds an entry for every code present in a classification histogram
    /// that has none yet. Code 0 shows under Unclassified, so it gets none.
    pub fn register_histogram(&mut self, histogram: &[i64]) {
        for (code, _) in (1..=u8::MAX)
            .zip(histogram.iter().skip(1))
            .filter(|(_, n)| **n > 0)
        {
            if let Err(index) = self
                .entries
                .binary_search_by_key(&u32::from(code), |e| e.index)
            {
                self.entries.insert(index, source_entry(code));
            }
        }
    }

    /// Adds a user class under the lowest free code from 64; `None` when
    /// 64-255 are all taken.
    pub fn add_user(&mut self, name: &str, color: [u8; 3]) -> Option<u8> {
        let code = (FIRST_USER_CODE..=u8::MAX).find(|code| {
            self.entries
                .iter()
                .all(|entry| entry.index != u32::from(*code))
        })?;
        let position = self
            .entries
            .partition_point(|entry| entry.index < u32::from(code));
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
        Some(code)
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
    /// at least 256: absent indices are visible grey, index 0 takes the
    /// Unclassified style.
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
            };
            len
        ];
        for entry in &self.entries {
            styles[entry.index as usize] = ClassStyle {
                color: entry.color,
                visible: entry.visible,
                highlight: entry.highlight,
            };
        }
        styles[0] = styles[usize::from(UNCLASSIFIED)];
        styles
    }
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
    fn standard_table_has_eight_classes() {
        let table = ClassTable::standard();
        assert_eq!(codes(&table), [1, 2, 3, 4, 5, 6, 7, 18]);
        assert!(table
            .entries()
            .all(|entry| entry.visible && entry.export && !entry.user));
    }

    #[test]
    fn histogram_registers_source_codes() {
        let mut table = ClassTable::standard();
        table.register_histogram(&histogram(&[0, 2, 9, 40]));
        assert_eq!(codes(&table), [1, 2, 3, 4, 5, 6, 7, 9, 18, 40]);
        let names: Vec<_> = table
            .entries()
            .filter(|entry| matches!(entry.index, 9 | 40))
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["Water", "Class 40"]);
    }

    #[test]
    fn user_class_takes_lowest_free_code() {
        let mut table = ClassTable::standard();
        table.register_histogram(&histogram(&[64]));
        assert_eq!(table.add_user("A", [1, 2, 3]), Some(65));
        assert_eq!(table.add_user("B", [1, 2, 3]), Some(66));
        assert!(table.entries().find(|e| e.index == 66).unwrap().user);
        let mut full = ClassTable::standard();
        full.register_histogram(&vec![1; 256]);
        assert_eq!(full.add_user("C", [0; 3]), None);
    }

    #[test]
    fn styles_map_code_zero_to_unclassified() {
        let mut table = ClassTable::standard();
        table.entry_mut(1).unwrap().visible = false;
        let styles = table.styles();
        assert!(!styles[0].visible && !styles[1].visible);
        assert!(styles[2].visible);
        assert_eq!(
            styles[200],
            ClassStyle {
                color: GREY,
                visible: true,
                highlight: false
            }
        );
    }

    #[test]
    fn deletion_classes_start_at_256() {
        let mut table = ClassTable::standard();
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
        let mut table = ClassTable::standard();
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

        let mut table = ClassTable::standard();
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
    fn saved_entries_override_the_standard_ones() {
        let mut entries: Vec<_> = ClassTable::standard().entries().cloned().collect();
        entries[1].visible = false;
        let rubble = ClassEntry {
            index: 70,
            code: Some(70),
            name: "Rubble".to_owned(),
            user: true,
            ..entries[0].clone()
        };
        entries.push(rubble);
        let table = ClassTable::from_entries(entries.into_iter().skip(1));
        assert_eq!(codes(&table), [1, 2, 3, 4, 5, 6, 7, 18, 70]);
        assert!(!table.entries().nth(1).unwrap().visible);
    }
}
