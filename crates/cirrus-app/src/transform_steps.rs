//! A cloud's transform history: one step per committed change of its cloud
//! matrix, and the CloudCompare-compatible text form of that matrix.

use std::fmt::Write as _;

use cirrus_render::Transform;
use glam::{DMat3, DMat4, DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::registration::utc_date_time;
use crate::scene_file::TransformDto;

const LAST_ROW: &str = "The last row must be 0 0 0 1.";
const NOT_RIGID: &str =
    "The matrix must be a rotation with one uniform scale (no shear, no mirror).";

/// One committed change of a cloud's transform.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformStep {
    pub cloud: u64,
    /// The cloud's transform after the change.
    pub transform: TransformDto,
    pub source: StepSource,
    /// UTC seconds.
    pub created: i64,
    /// Metres.
    #[serde(default)]
    pub rms: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepSource {
    Initial,
    Transform,
    Reset,
    Pairs,
    Fine,
    Matrix,
    Move,
    Rotate,
    Georeference,
    /// The step number whose change was inverted.
    Inverse(u32),
}

impl StepSource {
    pub fn label(&self) -> String {
        match self {
            Self::Initial => "Start".into(),
            Self::Transform => "Transform".into(),
            Self::Reset => "Reset".into(),
            Self::Pairs => "Pairs".into(),
            Self::Fine => "ICP".into(),
            Self::Matrix => "Matrix".into(),
            Self::Move => "Move".into(),
            Self::Rotate => "Rotate".into(),
            Self::Georeference => "Georeference".into(),
            Self::Inverse(n) => format!("Inverse of {n}"),
        }
    }
}

/// Source coordinates (the file's own) to scene coordinates; it does not
/// depend on the pivot.
pub fn cloud_matrix(transform: &Transform, offset: [f64; 3]) -> DMat4 {
    let offset = DVec3::from_array(offset);
    transform.local_to_world_matrix(offset) * DMat4::from_translation(-offset)
}

/// The transform with `matrix` as its cloud matrix, keeping `pivot`.
pub fn transform_for(matrix: DMat4, pivot: DVec3, offset: [f64; 3]) -> Result<Transform, String> {
    let last = [
        matrix.x_axis.w,
        matrix.y_axis.w,
        matrix.z_axis.w,
        matrix.w_axis.w,
    ];
    if ![0.0, 0.0, 0.0, 1.0]
        .iter()
        .zip(last)
        .all(|(want, got)| (got - want).abs() <= 1e-9)
    {
        return Err(LAST_ROW.into());
    }
    let a = DMat3::from_mat4(matrix);
    let det = a.determinant();
    if !det.is_finite() || det <= 0.0 {
        return Err(NOT_RIGID.into());
    }
    let scale = det.cbrt();
    let r = a * (1.0 / scale);
    if !(r.transpose() * r).abs_diff_eq(DMat3::IDENTITY, 1e-6) {
        return Err(NOT_RIGID.into());
    }
    let rotation = DQuat::from_mat3(&r).normalize();
    let op = DVec3::from_array(offset) + pivot;
    Ok(Transform {
        translation: matrix.w_axis.truncate() - op + scale * (rotation * op),
        rotation,
        pivot,
        scale,
    })
}

/// Four lines, row-major, twelve decimals: what CloudCompare reads.
pub fn matrix_text(matrix: DMat4) -> String {
    let mut out = String::new();
    for row in 0..4 {
        let cells: Vec<String> = (0..4)
            .map(|col| format!("{:.12}", matrix.col(col)[row]))
            .collect();
        let _ = writeln!(out, "{}", cells.join(" "));
    }
    out
}

/// Any 16 numbers separated by whitespace, commas or semicolons, row-major.
pub fn parse_matrix(text: &str) -> Result<DMat4, String> {
    let mut numbers = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        if token.is_empty() {
            continue;
        }
        match token.parse::<f64>() {
            Ok(n) if n.is_finite() => numbers.push(n),
            _ => return Err(format!("Not a number: {token}")),
        }
    }
    let numbers: [f64; 16] = numbers
        .try_into()
        .map_err(|_| "A matrix is 16 numbers, four per row.".to_string())?;
    Ok(DMat4::from_cols_array(&numbers).transpose())
}

fn step_matrix(step: &TransformStep, offset: [f64; 3]) -> DMat4 {
    cloud_matrix(&Transform::from(&step.transform), offset)
}

/// The change step `index` made: `M_index * M_(index - 1)^-1`, the identity
/// before the first step.
pub fn change(steps: &[&TransformStep], index: usize, offset: [f64; 3]) -> DMat4 {
    let before = match index {
        0 => DMat4::IDENTITY,
        _ => step_matrix(steps[index - 1], offset),
    };
    step_matrix(steps[index], offset) * before.inverse()
}

pub fn steps_csv(steps: &[&TransformStep], offset: [f64; 3]) -> String {
    let mut out = String::from("step,source,created_utc,rms_m");
    for row in 0..4 {
        for col in 0..4 {
            let _ = write!(out, ",m{row}{col}");
        }
    }
    out.push('\n');
    for (i, step) in steps.iter().enumerate() {
        let rms = step.rms.map(|r| r.to_string()).unwrap_or_default();
        let _ = write!(
            out,
            "{},{},{},{rms}",
            i + 1,
            step.source.label(),
            utc_date_time(step.created)
        );
        let m = step_matrix(step, offset);
        for row in 0..4 {
            for col in 0..4 {
                let _ = write!(out, ",{}", m.col(col)[row]);
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::EulerRot;

    const O: [f64; 3] = [1e6, 2e6, 50.0];

    fn sample() -> Transform {
        Transform {
            translation: DVec3::new(5.0, -2.0, 0.5),
            rotation: DQuat::from_euler(EulerRot::XYZ, 0.4, -1.1, 2.0),
            pivot: DVec3::new(1.0, 2.0, 3.0),
            scale: 1.3,
        }
    }

    fn close(a: DMat4, b: DMat4, tol: f64) -> bool {
        a.to_cols_array()
            .iter()
            .zip(b.to_cols_array())
            .all(|(x, y)| (x - y).abs() <= tol)
    }

    fn step(source: StepSource, translation: DVec3, rms: Option<f64>) -> TransformStep {
        let mut t = Transform::identity(DVec3::ZERO);
        t.translation = translation;
        TransformStep {
            cloud: 1,
            transform: TransformDto::from(&t),
            source,
            created: 0,
            rms,
        }
    }

    #[test]
    fn cloud_matrix_is_identity_at_rest() {
        let m = cloud_matrix(&Transform::identity(DVec3::new(1.0, 2.0, 3.0)), O);
        assert!(close(m, DMat4::IDENTITY, 1e-9));
    }

    #[test]
    fn cloud_matrix_round_trips_at_survey_offsets() {
        let t = sample();
        let back = transform_for(cloud_matrix(&t, O), t.pivot, O).unwrap();
        assert!((back.translation - t.translation).abs().max_element() < 1e-8);
        assert!(DMat3::from_quat(back.rotation).abs_diff_eq(DMat3::from_quat(t.rotation), 1e-12));
        assert!((back.scale - t.scale).abs() < 1e-12);
        let l = DVec3::new(0.5, -1.0, 2.0);
        let world = cloud_matrix(&t, O).transform_point3(DVec3::from_array(O) + l);
        assert!(
            (world - t.local_to_world(l, DVec3::from_array(O)))
                .abs()
                .max_element()
                < 1e-8
        );
    }

    #[test]
    fn cloudcompare_matrix_at_survey_offsets_applies() {
        let t = sample();
        let parsed = parse_matrix(&matrix_text(cloud_matrix(&t, O))).unwrap();
        let back = transform_for(parsed, t.pivot, O).unwrap();
        let l = DVec3::new(3.0, 4.0, 5.0);
        let direct = parsed.transform_point3(DVec3::from_array(O) + l);
        let via = back.local_to_world(l, DVec3::from_array(O));
        assert!((direct - via).abs().max_element() < 1e-6);
    }

    #[test]
    fn matrix_text_is_four_rows_cloudcompare_reads() {
        let row = |s: &str| format!("{s}\n");
        assert_eq!(
            matrix_text(DMat4::IDENTITY),
            row("1.000000000000 0.000000000000 0.000000000000 0.000000000000")
                + &row("0.000000000000 1.000000000000 0.000000000000 0.000000000000")
                + &row("0.000000000000 0.000000000000 1.000000000000 0.000000000000")
                + &row("0.000000000000 0.000000000000 0.000000000000 1.000000000000")
        );
        let m = cloud_matrix(&sample(), O);
        let back = parse_matrix(&matrix_text(m)).unwrap();
        for (a, b) in m.to_cols_array().iter().zip(back.to_cols_array()) {
            assert!((a - b).abs() <= 1e-12 * a.abs().max(1.0));
        }
    }

    #[test]
    fn parse_matrix_takes_cloudcompare_text_and_refuses_the_rest() {
        for text in [
            "1 0 0 10\n0 1 0 20\n0 0 1 30\n0 0 0 1\n",
            "1,0,0,10; 0,1,0,20; 0,0,1,30; 0,0,0,1",
        ] {
            let m = parse_matrix(text).unwrap();
            assert_eq!(m.w_axis.truncate(), DVec3::new(10.0, 20.0, 30.0));
        }
        assert_eq!(
            parse_matrix("1 0 0 0 0 1 0 0 0 0 1 0 0 0 0").unwrap_err(),
            "A matrix is 16 numbers, four per row."
        );
        assert_eq!(
            parse_matrix("1 0 0 0 0 1 0 0 0 0 1 0 0 0 x 1").unwrap_err(),
            "Not a number: x"
        );
        assert_eq!(
            parse_matrix("1 0 0 0 0 1 0 0 0 0 1 0 0 0 NaN 1").unwrap_err(),
            "Not a number: NaN"
        );
    }

    #[test]
    fn transform_for_refuses_shear_mirror_and_projective() {
        let shear_msg =
            "The matrix must be a rotation with one uniform scale (no shear, no mirror).";
        let pivot = DVec3::ZERO;
        let mut shear = DMat4::IDENTITY;
        shear.y_axis.x = 0.2; // entry (0, 1)
        assert_eq!(
            transform_for(shear, pivot, [0.0; 3]).unwrap_err(),
            shear_msg
        );
        let mirror = DMat4::from_scale(DVec3::new(-1.0, 1.0, 1.0));
        assert_eq!(
            transform_for(mirror, pivot, [0.0; 3]).unwrap_err(),
            shear_msg
        );
        let mut projective = DMat4::IDENTITY;
        projective.z_axis.w = 0.1; // entry (3, 2)
        assert_eq!(
            transform_for(projective, pivot, [0.0; 3]).unwrap_err(),
            "The last row must be 0 0 0 1."
        );
        let scaled = DMat4::from_scale_rotation_translation(
            DVec3::splat(2.0),
            DQuat::from_euler(EulerRot::XYZ, 0.3, 0.2, 0.1),
            DVec3::ZERO,
        );
        let t = transform_for(scaled, pivot, [0.0; 3]).unwrap();
        assert!((t.scale - 2.0).abs() < 1e-12);
    }

    #[test]
    fn move_and_rotate_steps() {
        assert_eq!(StepSource::Move.label(), "Move");
        assert_eq!(StepSource::Rotate.label(), "Rotate");
        let rotate = step(StepSource::Rotate, DVec3::X, None);
        let text = serde_json::to_string(&rotate).unwrap();
        assert_eq!(
            serde_json::from_str::<TransformStep>(&text).unwrap(),
            rotate
        );
    }

    #[test]
    fn change_and_csv() {
        let steps = [
            step(StepSource::Initial, DVec3::ZERO, None),
            step(StepSource::Transform, DVec3::new(1.0, 0.0, 0.0), None),
            step(StepSource::Pairs, DVec3::new(1.0, 2.0, 0.0), Some(0.004)),
        ];
        let refs: Vec<&TransformStep> = steps.iter().collect();
        let delta = change(&refs, 2, [0.0; 3]);
        assert!(close(
            delta,
            DMat4::from_translation(DVec3::new(0.0, 2.0, 0.0)),
            1e-12
        ));
        assert!(close(change(&refs, 0, [0.0; 3]), DMat4::IDENTITY, 1e-12));

        let csv = steps_csv(&refs, [0.0; 3]);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(
            lines[0],
            "step,source,created_utc,rms_m,m00,m01,m02,m03,m10,m11,m12,m13,m20,m21,m22,m23,m30,m31,m32,m33"
        );
        assert!(lines[3].starts_with("3,Pairs,"));
        assert!(lines[3].contains(",0.004,"));
        assert!(lines[1].contains(",,"));
    }
}
