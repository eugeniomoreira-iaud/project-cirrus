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

/// Everything a pick was rendered from, frozen at click time. Draw slots are
/// transient indices into `slots`; only `NodeKey` plus record index leave it.
pub(crate) struct PickSnapshot {
    pub request: u64,
    pub camera: Camera,
    pub viewport: [u32; 2],
    pub clouds: Vec<CloudView>,
    pub slots: Vec<NodeKey>,
}

/// Side of the square pick window in physical pixels, odd so the clicked
/// pixel is its centre. A click between splats still finds the nearest point.
pub(crate) const PICK_WINDOW: u32 = 17;

/// Clip-space transform that maps the `PICK_WINDOW` square centred on
/// physical `pixel` of `viewport` onto the pick target. With the shader's
/// viewport uniform set to the window size, splat radii, depth and coverage
/// match the full-size render exactly.
pub(crate) fn crop_to_window(pixel: [u32; 2], viewport: [u32; 2]) -> DMat4 {
    let width = f64::from(viewport[0].max(1));
    let height = f64::from(viewport[1].max(1));
    let n = f64::from(PICK_WINDOW);
    DMat4::from_cols(
        DVec4::new(width / n, 0.0, 0.0, 0.0),
        DVec4::new(0.0, height / n, 0.0, 0.0),
        DVec4::Z,
        DVec4::new(
            (width - 2.0 * f64::from(pixel[0]) - 1.0) / n,
            (1.0 - height + 2.0 * f64::from(pixel[1])) / n,
            0.0,
            1.0,
        ),
    )
}

/// The hit in a row-major `PICK_WINDOW` square nearest its centre; the
/// nearer depth breaks a tie.
pub(crate) fn nearest_hit(texels: impl Iterator<Item = ([u32; 2], f32)>) -> Option<PickId> {
    let centre = (PICK_WINDOW / 2) as i64;
    texels
        .enumerate()
        .filter_map(|(index, (raw, depth))| {
            let id = decode_id(raw, depth)?;
            let (x, y) = (
                (index as u32 % PICK_WINDOW) as i64,
                (index as u32 / PICK_WINDOW) as i64,
            );
            let distance = (x - centre).pow(2) + (y - centre).pow(2);
            Some((distance, depth, id))
        })
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, _, id)| id)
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
    }

    #[test]
    fn crop_centers_the_clicked_pixel() {
        // Pixel (3, 0) of a 4x2 viewport has its center at NDC (0.75, 0.5).
        let cropped = crop_to_window([3, 0], [4, 2]) * DVec4::new(0.75, 0.5, 0.25, 1.0);
        assert!(cropped
            .truncate()
            .abs_diff_eq(DVec3::new(0.0, 0.0, 0.25), 1e-12));
        // The next pixel right of (5, 5) in a 100x100 viewport is one window
        // pixel right of the centre: NDC x 2/n.
        let n = f64::from(PICK_WINDOW);
        let next = crop_to_window([5, 5], [100, 100]) * DVec4::new(-0.87, 0.89, 0.5, 1.0);
        assert!((next.x - 2.0 / n).abs() < 1e-12, "{next}");
        assert!(next.y.abs() < 1e-12, "{next}");
    }

    #[test]
    fn nearest_hit_prefers_the_centre_then_the_nearer_depth() {
        let n = PICK_WINDOW as usize;
        let miss = ([u32::MAX; 2], 1.0);
        let mut texels = vec![miss; n * n];
        assert_eq!(nearest_hit(texels.iter().copied()), None);
        // Two points three pixels from the centre: the nearer depth wins.
        let c = n / 2;
        texels[c * n + c + 3] = ([1, 10], 0.6);
        texels[(c + 3) * n + c] = ([2, 20], 0.4);
        texels[0] = ([3, 30], 0.1);
        let hit = nearest_hit(texels.iter().copied()).unwrap();
        assert_eq!((hit.draw_slot, hit.record_index), (2, 20));
        texels[c * n + c] = ([4, 40], 0.9);
        let hit = nearest_hit(texels.iter().copied()).unwrap();
        assert_eq!((hit.draw_slot, hit.record_index), (4, 40));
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
