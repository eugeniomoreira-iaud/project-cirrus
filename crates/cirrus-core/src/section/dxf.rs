use std::io::{Result, Write};

use super::Segment;

const LAYERS: [(&str, u8); 2] = [("CIRRUS_POINTS", 8), ("CIRRUS_LINES", 1)];

/// Spec 7.2: `999` per comment, HEADER, TABLES/LAYER, ENTITIES, EOF.
pub fn write_dxf(
    out: &mut dyn Write,
    comments: &[String],
    points: &[[f64; 2]],
    lines: &[Segment],
) -> Result<()> {
    for c in comments {
        write!(out, "999\n{c}\n")?;
    }
    write!(
        out,
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n0\nENDSEC\n"
    )?;
    write!(out, "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n2\n")?;
    for (name, colour) in LAYERS {
        write!(
            out,
            "0\nLAYER\n2\n{name}\n70\n0\n62\n{colour}\n6\nCONTINUOUS\n"
        )?;
    }
    write!(out, "0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n")?;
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
}
