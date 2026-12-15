//! Analyse → Segment planes: labels a Planes run's planes Wall, Floor,
//! Ceiling or Roof and selects a label into its class.

use cirrus_core::edits::{LayerKind, SelectOp};
use cirrus_core::segment::{label_planes, Label};

use super::CirrusApp;
use crate::classes::suggest_class;
use crate::planes_job::{self, PlanesParams};

#[derive(Default)]
pub(super) struct SegmentDialog {
    pub open: bool,
    pub run: Option<u64>,
    /// One label per plane of the run.
    pub labels: Vec<Label>,
    /// `label_planes` time, for the report.
    pub seconds: f64,
}

/// Colour of a new label class.
fn color(label: Label) -> [u8; 3] {
    match label {
        Label::Wall => [214, 160, 96],
        Label::Floor => [120, 144, 156],
        Label::Ceiling => [176, 190, 197],
        Label::Roof => [198, 40, 40],
    }
}

impl CirrusApp {
    /// The run to label: the shown Planes run, else the last one with planes.
    fn segment_run(&self) -> Option<&crate::analysis::AnalysisRun> {
        let has_planes = |r: &&crate::analysis::AnalysisRun| planes_job::plane_count(r) > 0;
        self.shown_planes_run().filter(has_planes).or_else(|| {
            self.scene
                .analysis
                .runs
                .iter()
                .rev()
                .find(|r| has_planes(r))
        })
    }

    pub(super) fn segment_reason(&self) -> Result<(), &'static str> {
        self.segment_run().map(|_| ()).ok_or("Detect planes first")
    }

    pub(super) fn open_segment_dialog(&mut self) {
        let Some(run) = self.segment_run() else {
            return;
        };
        let id = run.id;
        let planes = planes_job::summary(run)
            .map(|s| s.planes)
            .unwrap_or_default();
        let start = std::time::Instant::now();
        let labels = label_planes(&planes);
        self.segment_dialog = SegmentDialog {
            open: true,
            run: Some(id),
            labels,
            seconds: start.elapsed().as_secs_f64(),
        };
    }

    /// Class index of `label`'s class, created on first use.
    pub(super) fn label_class(&mut self, label: Label) -> u32 {
        let name = label.name();
        let classes = &mut self.scene.classes;
        if let Some(entry) = classes
            .entries()
            .find(|e| e.index < 256 && e.name.eq_ignore_ascii_case(name))
        {
            return entry.index;
        }
        let (code, _) = suggest_class(name, classes).expect("a free class code");
        classes
            .add_class(name, code, color(label))
            .expect("code is free");
        self.scene.mark_dirty();
        u32::from(code)
    }

    /// Pending selection of the dialog's `label` planes on the run's cloud.
    pub(super) fn select_label(&mut self, label: Label) -> Result<usize, String> {
        let gone = || "Cloud not open".to_owned();
        let run = self.segment_dialog.run.ok_or_else(gone)?;
        let record = self
            .scene
            .analysis
            .runs
            .iter()
            .find(|r| r.id == run)
            .ok_or_else(gone)?;
        let params: PlanesParams =
            serde_json::from_value(record.params.clone()).map_err(|_| gone())?;
        let planes: Vec<_> = (0..self.segment_dialog.labels.len())
            .filter(|&i| self.segment_dialog.labels[i] == label)
            .filter_map(|i| planes_job::plane_selection(record, i))
            .collect();
        let key = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == params.cloud)
            .ok_or_else(gone)?
            .key;
        let count = planes.len();
        if count == 0 {
            return Err(format!("No {} planes", label.name()));
        }
        self.scene.select_only(key);
        let mut last = None;
        for (i, plane) in planes.into_iter().enumerate() {
            last = Some(
                self.scene
                    .select(key, SelectOp::Add(LayerKind::Plane(plane)), i == 0)?,
            );
        }
        self.restart_selection(last.expect("count > 0"));
        let class = self.label_class(label);
        self.edit_tool.last_class = Some(class);
        self.edit_tool.message = Some(format!("Selected {count} {} planes.", label.name()));
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::app::planes::tests::{corner, detect, Harness};

    fn opened(dir: &std::path::Path) -> Harness {
        let mut harness = corner(dir);
        detect(&mut harness);
        harness.state_mut().open_segment_dialog();
        harness
    }

    #[test]
    fn opens_on_the_latest_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        assert_eq!(harness.state().segment_reason(), Err("Detect planes first"));
        detect(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.segment_reason(), Ok(()));
        app.open_segment_dialog();
        let mut labels = app.segment_dialog.labels.clone();
        labels.sort_by_key(|l| l.name());
        assert_eq!(labels, [Label::Roof, Label::Wall, Label::Wall]);
    }

    #[test]
    fn select_wall_makes_two_plane_ops() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        assert_eq!(harness.state_mut().select_label(Label::Wall), Ok(2));
        let app = harness.state();
        let id = app.scene.selection.unwrap();
        let (_, spec) = app.scene.edits.spec(id).unwrap();
        assert_eq!(spec.ops.len(), 2);
        assert!(spec
            .ops
            .iter()
            .all(|op| matches!(op, SelectOp::Add(LayerKind::Plane(_)))));
        let class = app.scene.classes.entries().find(|e| e.name == "Wall");
        assert_eq!(class.map(|e| e.index), Some(64));
        assert_eq!(app.edit_tool.last_class, Some(64));
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Selected 2 Wall planes.")
        );
        let start = Instant::now();
        while !harness
            .state()
            .scene
            .edits
            .count(id)
            .is_some_and(|(_, complete)| complete)
        {
            assert!(start.elapsed().as_secs() < 30, "selection did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        assert!(harness.state().scene.edits.count(id).unwrap().0 > 0);
    }

    #[test]
    fn select_reuses_the_class() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        let app = harness.state_mut();
        app.scene.classes.add_class("wall", 70, [1, 2, 3]).unwrap();
        app.select_label(Label::Wall).unwrap();
        app.select_label(Label::Wall).unwrap();
        let walls = |app: &CirrusApp| {
            app.scene
                .classes
                .entries()
                .filter(|e| e.name.eq_ignore_ascii_case("wall"))
                .count()
        };
        assert_eq!(walls(app), 1);
        assert_eq!(app.edit_tool.last_class, Some(70));
    }

    #[test]
    fn closed_cloud_selects_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        let app = harness.state_mut();
        app.scene.clouds.clear();
        let before = app.scene.classes.entries().count();
        assert_eq!(
            app.select_label(Label::Wall),
            Err("Cloud not open".to_owned())
        );
        assert!(app.scene.selection.is_none());
        assert_eq!(app.scene.classes.entries().count(), before);
    }
}
