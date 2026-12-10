use std::sync::{mpsc, Arc, Barrier};

use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::Quantizer;
use cirrus_core::NodeData;
use cirrus_render::gpu::GpuPoint;
use cirrus_render::{decoded_charge, upload_charge, Budget};

fn layout(rgb: bool, intensity: bool, normals: bool, extras: &[&str]) -> RecordLayout {
    let extras = extras
        .iter()
        .map(|name| (*name).to_string())
        .collect::<Vec<_>>();
    let attributes = RecordLayout::standard_attributes(rgb, intensity, normals, &extras);
    RecordLayout::from_attributes(&attributes).unwrap()
}

#[test]
fn reservation_reports_its_charge_and_budget_headroom() {
    let budget = Budget::new(100);
    let reservation = budget.reserve(40).unwrap();

    assert_eq!(reservation.bytes(), 40);
    assert_eq!(budget.available(), 60);
}

#[test]
fn in_flight_results_keep_their_charge_until_dropped() {
    let budget = Budget::new(100);
    let first = budget.reserve(60).unwrap();
    assert!(budget.reserve(41).is_none());
    assert_eq!(budget.used(), 60);
    drop(first);
    assert_eq!(budget.used(), 0);
    assert!(budget.reserve(100).is_some());
}

#[test]
fn sent_reservation_remains_charged_until_receiver_drops_it() {
    let budget = Budget::new(100);
    let (sender, receiver) = mpsc::channel();
    sender.send(budget.reserve(75).unwrap()).unwrap();
    assert_eq!(budget.used(), 75);
    drop(receiver.recv().unwrap());
    assert_eq!(budget.used(), 0);
}

#[test]
fn cancelled_send_releases_reservation() {
    let budget = Budget::new(100);
    let (sender, receiver) = mpsc::channel();
    drop(receiver);
    assert!(sender.send(budget.reserve(75).unwrap()).is_err());
    assert_eq!(budget.used(), 0);
}

#[test]
fn simultaneous_reservations_never_over_admit() {
    let budget = Arc::new(Budget::new(100));
    let barrier = Arc::new(Barrier::new(3));
    let workers = (0..2)
        .map(|_| {
            let budget = Arc::clone(&budget);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                budget.reserve(60)
            })
        })
        .collect::<Vec<_>>();
    barrier.wait();

    let reservations = workers
        .into_iter()
        .filter_map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(reservations.len(), 1);
    assert_eq!(budget.used(), 60);
    drop(reservations);
    assert_eq!(budget.used(), 0);
}

#[test]
fn decoded_charge_covers_wide_layout_allocations() {
    let layout = layout(
        true,
        true,
        true,
        &[
            "curvature",
            "classification-confidence",
            "scan-angle",
            "temperature",
        ],
    );
    let charge = decoded_charge(&layout, 10).unwrap();

    let mut bytes = Vec::new();
    for point in 0..10 {
        layout.write_record(
            &mut bytes,
            [point, point, point],
            Some([1, 2, 3]),
            Some(4),
            Some([0.0, 1.0, 0.0]),
            &[0.0; 4],
        );
    }
    let data = NodeData::decode(
        &bytes,
        &layout,
        &Quantizer {
            offset: [0.0; 3],
            scale: [1.0; 3],
        },
    );
    let allocated = std::mem::size_of::<NodeData>()
        + data.positions.capacity() * std::mem::size_of::<[f32; 3]>()
        + data.rgb.as_ref().unwrap().capacity() * std::mem::size_of::<[u16; 3]>()
        + data.intensity.as_ref().unwrap().capacity() * std::mem::size_of::<u16>()
        + data.normals.as_ref().unwrap().capacity() * std::mem::size_of::<[f32; 3]>()
        + data.extras.capacity() * std::mem::size_of::<(String, Vec<f32>)>()
        + data
            .extras
            .iter()
            .map(|(name, values)| name.capacity() + values.capacity() * std::mem::size_of::<f32>())
            .sum::<usize>();

    let decoded_vector_bytes = 2 * 10 * (12 + 6 + 2 + 12 + 4 * 4);
    let cloned_name_bytes = layout
        .extras
        .iter()
        .map(|(name, _)| name.len())
        .sum::<usize>();
    assert!(charge >= (decoded_vector_bytes + cloned_name_bytes) as u64);
    assert!(charge >= allocated as u64);
}

#[test]
fn decoded_charge_covers_classification_vector() {
    let mut attributes = RecordLayout::standard_attributes(false, false, false, &[]);
    attributes.push(cirrus_core::format::metadata::Attribute::new(
        "classification",
        cirrus_core::format::metadata::AttributeType::Uint8,
        1,
    ));
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let plain = self::layout(false, false, false, &[]);
    let points = 10_000;
    let charge = decoded_charge(&layout, points).unwrap();
    assert!(charge >= decoded_charge(&plain, points).unwrap() + 2 * u64::from(points));

    let mut bytes = Vec::new();
    for point in 0..points as i32 {
        layout.write_record(&mut bytes, [point, 0, 0], None, None, None, &[]);
        let at = bytes.len() - layout.record_size;
        layout.set_classification(&mut bytes[at..], 2);
    }
    let data = NodeData::decode(
        &bytes,
        &layout,
        &Quantizer {
            offset: [0.0; 3],
            scale: [1.0; 3],
        },
    );
    let classes = data.classification.as_ref().expect("classification");
    assert_eq!(classes.len(), points as usize);
    let allocated = std::mem::size_of::<NodeData>()
        + data.positions.capacity() * std::mem::size_of::<[f32; 3]>()
        + classes.capacity()
        + std::mem::size_of::<Vec<u8>>();
    assert!(charge >= allocated as u64);
}

#[test]
fn zero_point_charge_still_covers_allocations() {
    let layout = layout(true, true, false, &["curvature"]);
    assert!(decoded_charge(&layout, 0).unwrap() > 0);
    assert_eq!(upload_charge(0), Some(0));
}

#[test]
fn charge_overflow_rejects_admission() {
    let budget = Budget::new(u64::MAX);
    let reservation = budget.reserve(u64::MAX).unwrap();
    assert!(budget.reserve(1).is_none());
    drop(reservation);
    assert_eq!(
        upload_charge(u32::MAX),
        Some(u64::from(u32::MAX) * std::mem::size_of::<GpuPoint>() as u64)
    );
}
