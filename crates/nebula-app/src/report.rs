//! Operation reports: plain data written as Markdown, SVG charts and CSV
//! tables. Knows nothing about what the data means; plan 04 draws the same
//! `Chart` with `egui_plot` from `Chart::axes`.

use std::fmt::Write as _;
use std::path::Path;

/// Okabe-Ito blue, vermillion and bluish green; series by index.
pub const SERIES_COLOURS: [[u8; 3]; 3] =
    [[0x00, 0x72, 0xB2], [0xD5, 0x5E, 0x00], [0x00, 0x9E, 0x73]];

pub const MARKER_COLOUR: [u8; 3] = [0x8A, 0x93, 0x9E];
const MAX_MARKDOWN_ROWS: usize = 30;
// Plot area in the 640x360 view box.
const LEFT: f64 = 64.0;
const RIGHT: f64 = 624.0;
const TOP: f64 = 56.0;
const BOTTOM: f64 = 304.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Line,
    Dashed,
    /// Holds each y until the next x.
    Step,
    Points,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub kind: Kind,
    pub points: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    pub series: Vec<Series>,
    /// Vertical lines, one legend entry.
    pub markers: Option<(String, Vec<f64>)>,
    /// Horizontal band, low..high.
    pub band: Option<(String, [f64; 2])>,
    pub y_from_zero: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Num(f64),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub title: String,
    /// CSV file stem.
    pub name: String,
    /// Units in the names, e.g. `rmse_m`.
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Raw Markdown, headings included.
    Text(String),
    Table(Table),
    Chart(Chart),
}

#[derive(Clone, Debug, PartialEq)]
pub struct OperationReport {
    pub title: String,
    pub metadata: Vec<(String, String)>,
    pub blocks: Vec<Block>,
}

/// `("CRS", "EPSG:25829")`, or None without a code.
pub fn crs_row(crs: Option<u32>) -> Option<(String, String)> {
    crs.map(|code| ("CRS".to_owned(), format!("EPSG:{code}")))
}

/// Markdown number: 7 significant digits, but never fewer than 3 decimals
/// (millimetres on georeferenced metres), trailing zeros trimmed.
fn short(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let decimals = (6 - v.abs().log10().floor() as i32).max(3) as usize;
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').into()
    } else {
        s
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.into()
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out
}

/// Smallest 1-2-5 step covering the data in about five, range snapped outward.
fn axis(values: &[f64]) -> Axis {
    let (mut lo, mut hi) = values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        });
    if lo > hi {
        (lo, hi) = (0.0, 1.0);
    } else if lo == hi {
        let pad = if lo == 0.0 { 1.0 } else { lo.abs() * 0.01 };
        (lo, hi) = (lo - pad, hi + pad);
    }
    let raw = (hi - lo) / 5.0;
    let base = 10f64.powi(raw.log10().floor() as i32);
    let m = [1.0, 2.0, 5.0]
        .into_iter()
        .find(|m| raw / base <= m * (1.0 + 1e-9))
        .unwrap_or(10.0);
    let step = base * m;
    Axis {
        min: (lo / step + 1e-9).floor() * step,
        max: (hi / step - 1e-9).ceil() * step,
        step,
    }
}

impl Series {
    /// The points, with `Kind::Step` held as stairs.
    pub fn path(&self) -> Vec<[f64; 2]> {
        let mut path: Vec<[f64; 2]> = vec![];
        for &[x, y] in &self.points {
            if let (Kind::Step, Some(&[_, held])) = (self.kind, path.last()) {
                path.push([x, held]);
            }
            path.push([x, y]);
        }
        path
    }

    /// Drawn as dots: `Kind::Points`, or too few points for a line.
    pub fn dots(&self) -> bool {
        self.kind == Kind::Points || self.points.len() == 1
    }
}

impl Axis {
    fn ticks(self) -> impl Iterator<Item = f64> {
        let n = ((self.max - self.min) / self.step).round() as usize;
        (0..=n).map(move |i| self.min + i as f64 * self.step)
    }

    fn label(self, v: f64) -> String {
        let decimals = (-(self.step.log10() + 1e-9).floor()).max(0.0) as usize;
        let s = format!("{v:.decimals$}");
        match s.strip_prefix('-') {
            Some(t) if t.bytes().all(|b| b == b'0' || b == b'.') => t.into(),
            _ => s,
        }
    }
}

impl Chart {
    /// x from series points and markers, y from series points and the band
    /// (and 0 when `y_from_zero`). No data gives `[0, 1]`.
    pub fn axes(&self) -> (Axis, Axis) {
        let (mut xs, mut ys) = (vec![], vec![]);
        for p in self.series.iter().flat_map(|s| &s.points) {
            xs.push(p[0]);
            ys.push(p[1]);
        }
        if let Some((_, m)) = &self.markers {
            xs.extend(m);
        }
        if let Some((_, b)) = &self.band {
            ys.extend(b);
        }
        if self.y_from_zero && !ys.is_empty() {
            ys.push(0.0);
        }
        (axis(&xs), axis(&ys))
    }

    pub fn svg(&self) -> String {
        let (xa, ya) = self.axes();
        let marker = hex(MARKER_COLOUR);
        let px = |x: f64| LEFT + (x - xa.min) / (xa.max - xa.min) * (RIGHT - LEFT);
        let py = |y: f64| BOTTOM - (y - ya.min) / (ya.max - ya.min) * (BOTTOM - TOP);
        let mut o = vec![
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 360" font-family="Inter, system-ui, sans-serif">"#.to_string(),
            r##"<rect width="640" height="360" fill="#FFFFFF"/>"##.to_string(),
        ];
        for x in xa.ticks().map(px) {
            o.push(format!(r##"<line x1="{x:.1}" y1="{TOP:.1}" x2="{x:.1}" y2="{BOTTOM:.1}" stroke="#E4E7EB"/>"##));
        }
        for y in ya.ticks().map(py) {
            o.push(format!(r##"<line x1="{LEFT:.1}" y1="{y:.1}" x2="{RIGHT:.1}" y2="{y:.1}" stroke="#E4E7EB"/>"##));
        }
        if let Some((_, [lo, hi])) = &self.band {
            let (top, bottom) = (py(*hi), py(*lo));
            o.push(format!(
                r#"<rect x="{LEFT:.1}" y="{top:.1}" width="{:.1}" height="{:.1}" fill="{}" fill-opacity="0.15"/>"#,
                RIGHT - LEFT,
                bottom - top,
                hex(SERIES_COLOURS[0])
            ));
        }
        o.push(format!(
            r##"<rect x="{LEFT:.1}" y="{TOP:.1}" width="{:.1}" height="{:.1}" fill="none" stroke="#C9CED6"/>"##,
            RIGHT - LEFT,
            BOTTOM - TOP
        ));
        for x in self.markers.iter().flat_map(|(_, m)| m).map(|&m| px(m)) {
            o.push(format!(r#"<line x1="{x:.1}" y1="{TOP:.1}" x2="{x:.1}" y2="{BOTTOM:.1}" stroke="{marker}" stroke-width="1" stroke-dasharray="2 3"/>"#));
        }
        for (i, s) in self.series.iter().enumerate() {
            let c = hex(SERIES_COLOURS[i % 3]);
            if s.dots() {
                for p in &s.points {
                    o.push(format!(
                        r#"<circle cx="{:.1}" cy="{:.1}" r="3" fill="{c}"/>"#,
                        px(p[0]),
                        py(p[1])
                    ));
                }
                continue;
            }
            let path: Vec<_> = s
                .path()
                .iter()
                .map(|p| format!("{:.1},{:.1}", px(p[0]), py(p[1])))
                .collect();
            o.push(format!(
                r#"<polyline fill="none" {} points="{}"/>"#,
                stroke(s.kind, &c),
                path.join(" ")
            ));
        }
        for v in xa.ticks() {
            o.push(format!(
                r##"<text x="{:.1}" y="320" font-size="11" fill="#4B535C" text-anchor="middle">{}</text>"##,
                px(v),
                xa.label(v)
            ));
        }
        for v in ya.ticks() {
            o.push(format!(
                r##"<text x="58" y="{:.1}" font-size="11" fill="#4B535C" text-anchor="end">{}</text>"##,
                py(v) + 4.0,
                ya.label(v)
            ));
        }
        o.push(format!(
            r##"<text x="{:.1}" y="346" font-size="12" fill="#3D444C" text-anchor="middle">{}</text>"##,
            (LEFT + RIGHT) / 2.0,
            xml_escape(&self.x_label)
        ));
        o.push(format!(
            r##"<text transform="translate(18 {:.1}) rotate(-90)" font-size="12" fill="#3D444C" text-anchor="middle">{}</text>"##,
            (TOP + BOTTOM) / 2.0,
            xml_escape(&self.y_label)
        ));
        o.push(format!(
            r##"<text x="16" y="24" font-size="14" font-weight="600" fill="#1F2328">{}</text>"##,
            xml_escape(&self.title)
        ));
        // Legend: swatch drawn at x 0, then name; text width is estimated.
        let mut legend: Vec<(String, &str)> = vec![];
        for (i, s) in self.series.iter().enumerate() {
            let c = hex(SERIES_COLOURS[i % 3]);
            let swatch = if s.dots() {
                format!(r#"<circle cx="9" cy="40" r="3" fill="{c}"/>"#)
            } else {
                line_swatch(&stroke(s.kind, &c))
            };
            legend.push((swatch, &s.name));
        }
        if let Some((name, _)) = &self.markers {
            let style = format!(r#"stroke="{marker}" stroke-width="1" stroke-dasharray="2 3""#);
            legend.push((line_swatch(&style), name));
        }
        if let Some((name, _)) = &self.band {
            let swatch = format!(
                r#"<rect y="34" width="18" height="12" fill="{}" fill-opacity="0.15"/>"#,
                hex(SERIES_COLOURS[0])
            );
            legend.push((swatch, name));
        }
        let mut x = LEFT;
        for (swatch, name) in legend {
            o.push(format!(
                r##"<g transform="translate({x:.1} 0)">{swatch}<text x="24" y="44" font-size="11" fill="#4B535C">{}</text></g>"##,
                xml_escape(name)
            ));
            x += 40.0 + name.chars().count() as f64 * 6.5;
        }
        o.push("</svg>\n".into());
        o.join("\n")
    }
}

fn stroke(kind: Kind, colour: &str) -> String {
    let dash = if kind == Kind::Dashed {
        r#" stroke-dasharray="6 4""#
    } else {
        ""
    };
    format!(r#"stroke="{colour}" stroke-width="1.5"{dash}"#)
}

fn line_swatch(style: &str) -> String {
    format!(r#"<line x1="0" y1="40" x2="18" y2="40" {style}/>"#)
}

impl Table {
    pub fn csv(&self) -> String {
        let mut out = String::new();
        let header: Vec<_> = self.columns.iter().map(|c| csv_field(c)).collect();
        writeln!(out, "{}", header.join(",")).unwrap();
        for row in &self.rows {
            let cells: Vec<_> = row
                .iter()
                .map(|c| match c {
                    Cell::Num(v) => v.to_string(),
                    Cell::Text(t) => csv_field(t),
                })
                .collect();
            writeln!(out, "{}", cells.join(",")).unwrap();
        }
        out
    }

    fn markdown(&self) -> String {
        let mut out = format!("**{}**\n\n", self.title);
        if self.rows.len() > MAX_MARKDOWN_ROWS {
            write!(out, "{} rows: see `{}.csv`.", self.rows.len(), self.name).unwrap();
            return out;
        }
        writeln!(out, "| {} |", self.columns.join(" | ")).unwrap();
        writeln!(out, "|{}", "---|".repeat(self.columns.len())).unwrap();
        for row in &self.rows {
            let cells: Vec<_> = row
                .iter()
                .map(|c| match c {
                    Cell::Num(v) => short(*v),
                    Cell::Text(t) => t.replace('|', r"\|"),
                })
                .collect();
            writeln!(out, "| {} |", cells.join(" | ")).unwrap();
        }
        write!(out, "\nData: `{}.csv`.", self.name).unwrap();
        out
    }
}

impl OperationReport {
    /// `report.md` first, then charts, then CSVs, each in block order.
    pub fn files(&self) -> Vec<(String, String)> {
        let mut parts = vec![format!("# {}", self.title)];
        if !self.metadata.is_empty() {
            let lines: Vec<_> = self
                .metadata
                .iter()
                .map(|(k, v)| format!("- {k}: {v}"))
                .collect();
            parts.push(lines.join("\n"));
        }
        let (mut charts, mut csvs) = (vec![], vec![]);
        for block in &self.blocks {
            parts.push(match block {
                Block::Text(t) => t.clone(),
                Block::Table(t) => {
                    csvs.push((format!("{}.csv", t.name), t.csv()));
                    t.markdown()
                }
                Block::Chart(c) => {
                    let name = format!("chart-{}-{}.svg", charts.len() + 1, slug(&c.title));
                    charts.push((name.clone(), c.svg()));
                    format!("![{}]({name})", c.title)
                }
            });
        }
        let mut files = vec![("report.md".to_string(), parts.join("\n\n") + "\n")];
        files.extend(charts);
        files.extend(csvs);
        files
    }

    /// Writes into `folder`, creating it; refuses a folder with any entry.
    pub fn write(&self, folder: &Path) -> Result<(), String> {
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("Could not create {}: {e}", folder.display()))?;
        let mut entries = std::fs::read_dir(folder)
            .map_err(|e| format!("Could not read {}: {e}", folder.display()))?;
        if entries.next().is_some() {
            return Err(format!(
                "{} is not empty. Choose an empty folder.",
                folder.display()
            ));
        }
        for (name, text) in self.files() {
            std::fs::write(folder.join(&name), text)
                .map_err(|e| format!("Could not write {name}: {e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crs_row_names_the_code() {
        assert_eq!(
            crs_row(Some(25829)),
            Some(("CRS".to_owned(), "EPSG:25829".to_owned()))
        );
        assert_eq!(crs_row(None), None);
    }

    fn s(name: &str, kind: Kind, points: &[[f64; 2]]) -> Series {
        Series {
            name: name.into(),
            kind,
            points: points.to_vec(),
        }
    }

    fn chart(title: &str, series: Vec<Series>) -> Chart {
        Chart {
            title: title.into(),
            x_label: "x".into(),
            y_label: "y".into(),
            series,
            markers: None,
            band: None,
            y_from_zero: false,
        }
    }

    fn convergence() -> Chart {
        Chart {
            title: "Convergence".into(),
            x_label: "Iteration".into(),
            y_label: "RMSE (mm)".into(),
            series: vec![
                s(
                    "RMSE",
                    Kind::Line,
                    &[
                        [1.0, 9.3],
                        [2.0, 6.1],
                        [3.0, 4.0],
                        [4.0, 3.2],
                        [5.0, 3.1],
                        [6.0, 2.0],
                        [7.0, 1.9],
                    ],
                ),
                s(
                    "Threshold",
                    Kind::Dashed,
                    &[
                        [1.0, 20.0],
                        [2.0, 15.0],
                        [3.0, 11.0],
                        [4.0, 8.0],
                        [5.0, 8.0],
                        [6.0, 6.0],
                        [7.0, 6.0],
                    ],
                ),
            ],
            markers: Some(("Level start".into(), vec![1.0, 5.0])),
            band: None,
            y_from_zero: true,
        }
    }

    fn table(name: &str, rows: Vec<Vec<Cell>>) -> Table {
        Table {
            title: "Pairs".into(),
            name: name.into(),
            columns: vec!["a_m".into(), "b".into()],
            rows,
        }
    }

    fn report(blocks: Vec<Block>) -> OperationReport {
        OperationReport {
            title: "T".into(),
            metadata: vec![("Date".into(), "d".into())],
            blocks,
        }
    }

    fn close(a: Axis, min: f64, max: f64, step: f64) -> bool {
        (a.min - min).abs() < 1e-12 && (a.max - max).abs() < 1e-12 && (a.step - step).abs() < 1e-12
    }

    #[test]
    fn axes_snap_to_1_2_5_steps() {
        assert_eq!(
            convergence().axes(),
            (
                Axis {
                    min: 0.0,
                    max: 8.0,
                    step: 2.0
                },
                Axis {
                    min: 0.0,
                    max: 20.0,
                    step: 5.0
                }
            )
        );
    }

    #[test]
    fn chart_svg_matches_snapshot() {
        let svg = convergence().svg();
        assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 360""#));
        for needle in [
            "Inter, system-ui, sans-serif",
            r#"stroke-dasharray="6 4""#,
            "#0072B2",
            ">20<",
        ] {
            assert!(svg.contains(needle), "missing {needle}");
        }
        assert!(!svg.contains("<script") && !svg.contains("href"));

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots/report_chart.svg");
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &svg).unwrap();
        }
        // git may check the snapshot out with CRLF on Windows
        let want = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(svg, want, "run with UPDATE_SNAPSHOTS=1 to update");
    }

    #[test]
    fn step_series_holds_y_until_the_next_x() {
        let c = chart("S", vec![s("a", Kind::Step, &[[0.0, 1.0], [2.0, 3.0]])]);
        assert!(c
            .svg()
            .contains(r#"points="64.0,304.0 624.0,304.0 624.0,56.0""#));
    }

    #[test]
    fn degenerate_charts_stay_finite() {
        let empty = chart("Empty", vec![]);
        let (x, y) = empty.axes();
        assert!(close(x, 0.0, 1.0, 0.2) && close(y, 0.0, 1.0, 0.2));

        let one = chart("One", vec![s("a", Kind::Points, &[[1.0, 5.0]])]);
        let (x, y) = one.axes();
        for a in [x, y] {
            assert!(a.min.is_finite() && a.max.is_finite() && a.step > 0.0);
            assert!(a.min < a.max);
        }

        let flat = chart(
            "Flat",
            vec![s(
                "a",
                Kind::Line,
                &[[1.0, 1.0127], [2.0, 1.0127], [3.0, 1.0127]],
            )],
        );
        assert!(close(flat.axes().1, 1.0, 1.025, 0.005));

        for c in [empty, one, flat] {
            let svg = c.svg();
            assert!(!svg.contains("NaN") && !svg.contains("inf"), "{}", c.title);
        }
    }

    #[test]
    fn one_point_line_series_draws_a_dot() {
        let svg = chart("One", vec![s("a", Kind::Line, &[[1.0, 5.0]])]).svg();
        // The point and its legend swatch.
        assert_eq!(
            svg.matches(r##"r="3" fill="#0072B2"/>"##).count(),
            2,
            "{svg}"
        );
        assert_eq!(svg.matches("<circle").count(), 2, "{svg}");
        assert!(!svg.contains("<polyline"), "{svg}");
    }

    #[test]
    fn step_path_holds_each_y() {
        let points = [[0.0, 1.0], [1.0, 2.0], [2.0, 0.0]];
        assert_eq!(
            s("a", Kind::Step, &points).path(),
            [[0.0, 1.0], [1.0, 1.0], [1.0, 2.0], [2.0, 2.0], [2.0, 0.0]]
        );
        assert_eq!(s("a", Kind::Line, &points).path(), points);
    }

    #[test]
    fn escapes_names_in_svg_csv_and_markdown() {
        let svg = chart(r#"A<B & "C""#, vec![]).svg();
        assert!(svg.contains("A&lt;B &amp; &quot;C&quot;"));
        assert!(!svg.contains("A<B"));

        let t = table(
            "t",
            vec![vec![
                Cell::Text(r#"a,"b""#.into()),
                Cell::Text("x|y".into()),
            ]],
        );
        assert!(t.csv().contains(r#""a,""b""""#));
        let r = report(vec![Block::Table(t)]);
        assert!(r.files()[0].1.contains(r"x\|y"));
    }

    #[test]
    fn csv_keeps_full_precision() {
        let t = table("t", vec![vec![Cell::Num(0.1 + 0.2), Cell::Num(3.0)]]);
        assert_eq!(t.csv(), "a_m,b\n0.30000000000000004,3\n");
    }

    #[test]
    fn markdown_numbers_use_7_significant_digits() {
        for (v, want) in [
            (6.123456789, "6.123457"),
            (1.0127, "1.0127"),
            (0.00012345678, "0.0001234568"),
            (42.0, "42"),
            (-0.0, "0"),
            (1234.56789, "1234.568"),
            (4123456.789, "4123456.789"),
        ] {
            assert_eq!(short(v), want);
        }
    }

    #[test]
    fn tables_over_30_rows_point_to_their_csv() {
        let rows = |n: usize| vec![vec![Cell::Num(1.0), Cell::Num(2.0)]; n];
        let md = |n| report(vec![Block::Table(table("t", rows(n)))]).files();

        let files = md(30);
        assert_eq!(
            files[0]
                .1
                .lines()
                .filter(|l| l.starts_with("| 1 |"))
                .count(),
            30
        );
        assert!(files[0].1.contains("Data: `t.csv`."));
        assert_eq!(files[1].0, "t.csv");

        let files = md(31);
        assert!(files[0].1.contains("31 rows: see `t.csv`."));
        assert!(!files[0].1.contains("| 1 |"));
        assert_eq!(files[1].0, "t.csv");
    }

    #[test]
    fn files_are_named_in_order() {
        let r = report(vec![
            Block::Text("## Intro".into()),
            Block::Chart(chart("Convergence", vec![])),
            Block::Table(table("pairs", vec![])),
            Block::Chart(chart("Residual histogram", vec![])),
        ]);
        let files = r.files();
        let names: Vec<_> = files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "report.md",
                "chart-1-convergence.svg",
                "chart-2-residual-histogram.svg",
                "pairs.csv"
            ]
        );
        let md = &files[0].1;
        assert!(md.starts_with("# T\n\n- Date: d\n\n## Intro\n\n"));
        assert!(
            md.find("![Convergence](chart-1-convergence.svg)").unwrap() < md.find("**").unwrap()
        );
    }

    #[test]
    fn write_refuses_a_non_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("out");
        let r = report(vec![
            Block::Chart(chart("Convergence", vec![])),
            Block::Table(table("pairs", vec![])),
        ]);
        r.write(&folder).unwrap();
        let read = || {
            let mut v: Vec<_> = std::fs::read_dir(&folder)
                .unwrap()
                .map(|e| {
                    let p = e.unwrap().path();
                    (
                        p.file_name().unwrap().to_string_lossy().into_owned(),
                        std::fs::read_to_string(p).unwrap(),
                    )
                })
                .collect();
            v.sort();
            v
        };
        let mut want = r.files();
        want.sort();
        assert_eq!(read(), want);

        let err = r.write(&folder).unwrap_err();
        assert!(
            err.contains("is not empty. Choose an empty folder."),
            "{err}"
        );
        assert_eq!(read(), want);
    }
}
