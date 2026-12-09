use cirrus_core::NodeData;
use glam::{DMat4, DVec3, DVec4};

use crate::{Camera, CloudKey, CloudView, NodeKey, PickHit, PointRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickId {
    pub draw_slot: u32,
    pub record_index: u32,
}

pub fn decode_id(raw: [u32; 2], depth: f32) -> Option<PickId> {
    if raw[0] == u32::MAX
        || raw[1] == u32::MAX
        || !depth.is_finite()
        || !(0.0..1.0).contains(&depth)
    {
        return None;
    }
    Some(PickId {
        draw_slot: raw[0],
        record_index: raw[1],
    })
}

pub fn row_pitch(bytes: u32) -> Option<u32> {
    bytes.checked_add(255).map(|n| (n / 256) * 256)
}

/// Everything a pick was rendered from, frozen at click time. Draw slots are
/// transient indices into `slots`; only `NodeKey` plus record index leave it.
pub(crate) struct PickSnapshot {
    pub request: u64,
    pub camera: Camera,
    pub viewport: [u32; 2],
    pub clouds: Vec<CloudView>,
    pub slots: Vec<NodeKey>,
}

/// Clip-space transform that maps physical `pixel` of `viewport` onto a 1x1
/// target. With the shader's viewport uniform set to `[1, 1]`, splat radii,
/// depth and coverage at that pixel match the full-size render exactly.
pub(crate) fn crop_to_pixel(pixel: [u32; 2], viewport: [u32; 2]) -> DMat4 {
    let width = f64::from(viewport[0].max(1));
    let height = f64::from(viewport[1].max(1));
    DMat4::from_cols(
        DVec4::new(width, 0.0, 0.0, 0.0),
        DVec4::new(0.0, height, 0.0, 0.0),
        DVec4::Z,
        DVec4::new(
            width - 2.0 * f64::from(pixel[0]) - 1.0,
            1.0 - height + 2.0 * f64::from(pixel[1]),
            0.0,
            1.0,
        ),
    )
}

pub(crate) fn resolve_hit(
    cloud: CloudKey,
    node_name: String,
    data: &NodeData,
    record_index: u32,
) -> Result<PickHit, String> {
    let index = record_index as usize;
    let Some(position) = data.positions.get(index) else {
        return Err(format!(
            "picked record {record_index} is outside node {node_name} ({} records)",
            data.len()
        ));
    };
    Ok(PickHit {
        point: PointRef {
            cloud,
            node_name,
            record_index,
            local_position: DVec3::from_array(position.map(f64::from)),
        },
        rgb: data
            .rgb
            .as_ref()
            .and_then(|values| values.get(index).copied()),
        intensity: data
            .intensity
            .as_ref()
            .and_then(|values| values.get(index).copied()),
        normal: data
            .normals
            .as_ref()
            .and_then(|values| values.get(index).copied()),
        extras: data
            .extras
            .iter()
            .filter_map(|(name, values)| Some((name.clone(), *values.get(index)?)))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picking_preserves_record_zero_and_rejects_background() {
        assert_eq!(
            decode_id([7, 0], 0.5),
            Some(PickId {
                draw_slot: 7,
                record_index: 0
            })
        );
        assert_eq!(decode_id([u32::MAX, u32::MAX], 1.0), None);
        assert_eq!(decode_id([7, 0], f32::NAN), None);
        assert_eq!(row_pitch(8), Some(256));
        assert_eq!(row_pitch(260), Some(512));
        assert_eq!(row_pitch(u32::MAX), None);
    }

    #[test]
    fn crop_centers_the_clicked_pixel() {
        // Pixel (3, 0) of a 4x2 viewport has its center at NDC (0.75, 0.5).
        let cropped = crop_to_pixel([3, 0], [4, 2]) * DVec4::new(0.75, 0.5, 0.25, 1.0);
        assert!(cropped
            .truncate()
            .abs_diff_eq(DVec3::new(0.0, 0.0, 0.25), 1e-12));
    }

    #[test]
    fn hit_resolution_validates_the_record_and_keeps_extras() {
        let cloud = CloudKey {
            id: 1,
            generation: 1,
        };
        let data = NodeData {
            positions: vec![[1.0, 2.0, 3.0]],
            intensity: Some(vec![9]),
            extras: vec![("gps_time".to_owned(), vec![4.5])],
            ..NodeData::default()
        };
        let hit = resolve_hit(cloud, "r0".to_owned(), &data, 0).unwrap();
        assert_eq!(hit.point.node_name, "r0");
        assert_eq!(hit.point.local_position, DVec3::new(1.0, 2.0, 3.0));
        assert_eq!(hit.intensity, Some(9));
        assert_eq!(hit.rgb, None);
        assert_eq!(hit.extras, vec![("gps_time".to_owned(), 4.5)]);
        assert!(resolve_hit(cloud, "r0".to_owned(), &data, 1).is_err());
    }
}
