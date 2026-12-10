//! The scene's class table: names, colors, visibility and export flags per
//! LAS classification code, shared by every cloud in the scene.

use cirrus_render::ClassStyle;

/// Lowest code a user class may take; 8-63 stay free for source codes.
const FIRST_USER_CODE: u8 = 64;
const UNCLASSIFIED: u8 = 1;
/// Source codes the converter keeps, always listed: Unclassified, Ground,
/// the three vegetation heights, Building, Low Noise and High Noise.
const STANDARD_CODES: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 18];
const GREY: [u8; 3] = [170; 3];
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
pub struct ClassEntry {
    pub code: u8,
    pub name: String,
    pub color: [u8; 3],
    pub visible: bool,
    pub export: bool,
    pub user: bool,
}

/// Entries ordered by code; code 0 never has an entry of its own.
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
        code,
        name: las_class_name(code),
        color: default_color(code),
        visible: true,
        export: true,
        user: false,
    }
}

impl ClassTable {
    pub fn standard() -> Self {
        Self {
            entries: STANDARD_CODES.map(source_entry).to_vec(),
        }
    }

    /// The standard table with `entries` laid over it: a saved entry replaces
    /// the standard one of its code, the rest are added. Code 0 is dropped.
    pub fn from_entries(entries: impl IntoIterator<Item = ClassEntry>) -> Self {
        let mut table = Self::standard();
        for entry in entries.into_iter().filter(|entry| entry.code != 0) {
            match table.entries.binary_search_by_key(&entry.code, |e| e.code) {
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
            if let Err(index) = self.entries.binary_search_by_key(&code, |e| e.code) {
                self.entries.insert(index, source_entry(code));
            }
        }
    }

    /// Adds a user class under the lowest free code from 64; `None` when
    /// 64-255 are all taken.
    pub fn add_user(&mut self, name: &str, color: [u8; 3]) -> Option<u8> {
        let code = (FIRST_USER_CODE..=u8::MAX)
            .find(|code| self.entries.iter().all(|entry| entry.code != *code))?;
        let index = self.entries.partition_point(|entry| entry.code < code);
        self.entries.insert(
            index,
            ClassEntry {
                code,
                name: name.to_owned(),
                color,
                visible: true,
                export: true,
                user: true,
            },
        );
        Some(code)
    }

    pub fn entries(&self) -> impl Iterator<Item = &ClassEntry> {
        self.entries.iter()
    }

    pub fn entry_mut(&mut self, code: u8) -> Option<&mut ClassEntry> {
        self.entries.iter_mut().find(|entry| entry.code == code)
    }

    /// The renderer palette: absent codes are visible grey, code 0 takes the
    /// Unclassified style.
    pub fn styles(&self) -> [ClassStyle; 256] {
        let mut styles = [ClassStyle {
            color: GREY,
            visible: true,
        }; 256];
        for entry in &self.entries {
            styles[usize::from(entry.code)] = ClassStyle {
                color: entry.color,
                visible: entry.visible,
            };
        }
        styles[0] = styles[usize::from(UNCLASSIFIED)];
        styles
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(table: &ClassTable) -> Vec<u8> {
        table.entries().map(|entry| entry.code).collect()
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
            .filter(|entry| matches!(entry.code, 9 | 40))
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
        assert!(table.entries().find(|e| e.code == 66).unwrap().user);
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
                visible: true
            }
        );
    }

    #[test]
    fn saved_entries_override_the_standard_ones() {
        let mut entries: Vec<_> = ClassTable::standard().entries().cloned().collect();
        entries[1].visible = false;
        let rubble = ClassEntry {
            code: 70,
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
