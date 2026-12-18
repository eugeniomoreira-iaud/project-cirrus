use std::io::{Result, Write};

use super::Segment;

const LAYERS: [(&str, u8); 2] = [("CIRRUS_POINTS", 8), ("CIRRUS_LINES", 1)];

/// Comments, HEADER, TABLES/LAYER and the ENTITIES opener.
fn write_head(out: &mut dyn Write, comments: &[String], layers: &[(&str, u8)]) -> Result<()> {
    for c in comments {
        write!(out, "999\n{c}\n")?;
    }
    write!(
        out,
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n0\nENDSEC\n"
    )?;
    write!(
        out,
        "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n{}\n",
        layers.len()
    )?;
    for (name, colour) in layers {
        write!(
            out,
            "0\nLAYER\n2\n{name}\n70\n0\n62\n{colour}\n6\nCONTINUOUS\n"
        )?;
    }
    write!(out, "0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n")
}

/// Spec 7.2: `999` per comment, HEADER, TABLES/LAYER, ENTITIES, EOF.
pub fn write_dxf(
    out: &mut dyn Write,
    comments: &[String],
    points: &[[f64; 2]],
    lines: &[Segment],
) -> Result<()> {
    write_head(out, comments, &LAYERS)?;
    for [u, v] in points {
        write!(
            out,
            "0\nPOINT\n8\n{}\n10\n{u:.4}\n20\n{v:.4}\n30\n0.0000\n",
            LAYERS[0].0
        )?;
    }
    for s in lines {
        write!(
            out,
            "0\nLINE\n8\n{}\n10\n{:.4}\n20\n{:.4}\n30\n0.0000\n11\n{:.4}\n21\n{:.4}\n31\n0.0000\n",
            LAYERS[1].0, s.u1, s.v1, s.u2, s.v2
        )?;
    }
    write!(out, "0\nENDSEC\n0\nEOF\n")
}

/// One polyline: layer index into `layers`, closed flag, 3D vertices.
pub struct Polyline<'a> {
    pub layer: usize,
    pub closed: bool,
    pub points: &'a [[f64; 3]],
}

/// Same framing as `write_dxf`, with 3D `POLYLINE`/`VERTEX`/`SEQEND` entities.
pub fn write_polylines_dxf(
    out: &mut dyn Write,
    comments: &[String],
    layers: &[(&str, u8)],
    polylines: &[Polyline],
) -> Result<()> {
    write_head(out, comments, layers)?;
    for p in polylines {
        let layer = layers[p.layer].0;
        let z = p.points.first().map_or(0.0, |v| v[2]);
        write!(
            out,
            "0\nPOLYLINE\n8\n{layer}\n66\n1\n70\n{}\n10\n0.0\n20\n0.0\n30\n{z:.4}\n",
            8 + u8::from(p.closed)
        )?;
        for [x, y, z] in p.points {
            write!(
                out,
                "0\nVERTEX\n8\n{layer}\n10\n{x:.4}\n20\n{y:.4}\n30\n{z:.4}\n70\n32\n"
            )?;
        }
        write!(out, "0\nSEQEND\n8\n{layer}\n")?;
    }
    write!(out, "0\nENDSEC\n0\nEOF\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(u1: f64, v1: f64, u2: f64, v2: f64) -> Segment {
        Segment {
            u1,
            v1,
            u2,
            v2,
            inliers: 30,
            rms: 0.0,
        }
    }

    fn render(comments: &[String], points: &[[f64; 2]], lines: &[Segment]) -> String {
        let mut buf = Vec::new();
        write_dxf(&mut buf, comments, points, lines).unwrap();
        String::from_utf8(buf).unwrap()
    }

    #[test]
    fn dxf_matches_the_golden_text() {
        const GOLDEN: &str =
            "999\nSection 1\n0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n0\nENDSEC\n\
0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n2\n\
0\nLAYER\n2\nCIRRUS_POINTS\n70\n0\n62\n8\n6\nCONTINUOUS\n\
0\nLAYER\n2\nCIRRUS_LINES\n70\n0\n62\n1\n6\nCONTINUOUS\n\
0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
0\nPOINT\n8\nCIRRUS_POINTS\n10\n1.0000\n20\n2.0000\n30\n0.0000\n\
0\nLINE\n8\nCIRRUS_LINES\n10\n0.0000\n20\n0.0000\n30\n0.0000\n11\n3.0000\n21\n4.0000\n31\n0.0000\n\
0\nENDSEC\n0\nEOF\n";
        let got = render(
            &["Section 1".into()],
            &[[1.0, 2.0]],
            &[seg(0.0, 0.0, 3.0, 4.0)],
        );
        assert_eq!(got, GOLDEN);
    }

    #[test]
    fn dxf_parses_back() {
        let mut state = 7u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as f64 / (1u64 << 31) as f64 * 20.0 - 10.0
        };
        let points: Vec<[f64; 2]> = (0..100).map(|_| [next(), next()]).collect();
        let lines: Vec<Segment> = (0..7)
            .map(|_| seg(next(), next(), next(), next()))
            .collect();
        let text = render(&[], &points, &lines);
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows.len() % 2, 0);
        let pairs: Vec<(&str, &str)> = rows.chunks(2).map(|c| (c[0], c[1])).collect();
        let f = |p: &[(&str, &str)], code: &str| -> f64 {
            p.iter()
                .find(|(c, _)| *c == code)
                .unwrap()
                .1
                .parse()
                .unwrap()
        };
        let round = |x: f64| (x * 1e4).round() / 1e4;
        let (mut np, mut nl) = (0, 0);
        for (i, (c, v)) in pairs.iter().enumerate() {
            if *c != "0" || (*v != "POINT" && *v != "LINE") {
                continue;
            }
            let end = pairs[i + 1..]
                .iter()
                .position(|(c, _)| *c == "0")
                .unwrap_or(0);
            let e = &pairs[i + 1..=i + end];
            assert_eq!(f(e, "30"), 0.0);
            if *v == "POINT" {
                assert_eq!(
                    (f(e, "10"), f(e, "20")),
                    (round(points[np][0]), round(points[np][1]))
                );
                np += 1;
            } else {
                let s = lines[nl];
                assert_eq!(f(e, "31"), 0.0);
                assert_eq!(
                    [f(e, "10"), f(e, "20"), f(e, "11"), f(e, "21")],
                    [round(s.u1), round(s.v1), round(s.u2), round(s.v2)]
                );
                nl += 1;
            }
        }
        assert_eq!((np, nl), (100, 7));
    }

    #[test]
    fn polylines_parse_back() {
        let a = [[0.0, 0.0, 5.0], [1.0, 0.0, 5.0], [1.0, 1.0, 5.0]];
        let b = [[2.0, 2.0, 7.5], [3.5, 2.25, 7.5]];
        let polys = [
            Polyline {
                layer: 0,
                closed: true,
                points: &a,
            },
            Polyline {
                layer: 1,
                closed: false,
                points: &b,
            },
        ];
        let mut buf = Vec::new();
        write_polylines_dxf(&mut buf, &[], &[("A", 8), ("B", 7)], &polys).unwrap();
        let text = String::from_utf8(buf).unwrap();
        let rows: Vec<&str> = text.lines().collect();
        let pairs: Vec<(&str, &str)> = rows.chunks(2).map(|c| (c[0], c[1])).collect();
        let count = |name: &str| {
            pairs
                .iter()
                .filter(|(c, v)| *c == "0" && *v == name)
                .count()
        };
        assert_eq!(
            (count("POLYLINE"), count("VERTEX"), count("SEQEND")),
            (2, 5, 2)
        );
        assert!(text.contains("TABLE\n2\nLAYER\n70\n2\n"));
        let num = |s: &str| s.parse::<f64>().unwrap();
        let mut flags = Vec::new();
        let (mut verts, mut elev) = (Vec::new(), Vec::new());
        let mut in_poly = false;
        for (i, (c, v)) in pairs.iter().enumerate() {
            match (*c, *v) {
                ("0", "POLYLINE") => in_poly = true,
                ("0", "VERTEX") => {
                    in_poly = false;
                    let f = |code: &str| {
                        num(pairs[i + 1..].iter().find(|(c, _)| *c == code).unwrap().1)
                    };
                    verts.push([f("10"), f("20"), f("30")]);
                }
                ("70", v) if in_poly => flags.push(v.to_string()),
                ("30", v) if in_poly => elev.push(num(v)),
                _ => {}
            }
        }
        assert_eq!(flags, ["9", "8"]);
        assert_eq!(elev, [5.0, 7.5]);
        for (g, w) in verts.iter().zip(a.iter().chain(b.iter())) {
            assert!((0..3).all(|k| (g[k] - w[k]).abs() < 1e-4));
        }
    }
}
