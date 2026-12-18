//! Merges clouds into one new octree cache.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::convert::{
    build_pool, convert_sources, partial_dir_of, remove_existing, CancelToken, ConvertOptions,
    ConvertReport, NormalsMode, ProgressFn,
};
use crate::source::{octree_info, AttributeSet, MergeInput, OctreeSource, PointSource, SourceInfo};
use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct MergeOptions {
    pub name: String,
    pub output: PathBuf,
    /// Adds the **Source** extra: the index of the input each point came from.
    pub source_field: bool,
    pub memory_budget: Option<u64>,
    pub threads: Option<usize>,
}

/// Writes every point the inputs still have, with the union of their
/// attributes, to `opts.output`. Refuses an `output` or `<output>.partial`
/// that exists; on any error removes the `.partial` it made.
pub fn merge_clouds(
    inputs: Vec<MergeInput>,
    opts: &MergeOptions,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<ConvertReport> {
    let nothing = || Error::Invalid("Nothing to merge".to_string());
    if inputs.is_empty() {
        return Err(nothing());
    }
    let partial = partial_dir_of(&opts.output);
    for path in [&opts.output, &partial] {
        if path.exists() {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} already exists", path.display()),
            )));
        }
    }

    let infos: Vec<SourceInfo> = inputs.iter().map(octree_info).collect();
    let mut set = AttributeSet::union(&infos);
    let mut descriptions = BTreeMap::new();
    let mut source_name = None;
    if opts.source_field {
        let name = (1..)
            .map(|n| {
                if n == 1 {
                    "Source".to_string()
                } else {
                    format!("Source {n}")
                }
            })
            .find(|name| !set.extras.contains(name))
            .unwrap();
        let names: Vec<&str> = inputs.iter().map(|input| input.name.as_str()).collect();
        let labels = serde_json::to_string(&names).map_err(|e| Error::Invalid(e.to_string()))?;
        descriptions.insert(name.clone(), labels);
        set.extras.push(name.clone());
        source_name = Some(name);
    }

    let convert = ConvertOptions {
        inputs: Vec::new(),
        output: opts.output.clone(),
        spacing: None,
        memory_budget: opts.memory_budget,
        threads: opts.threads,
        force: false,
        normals: NormalsMode::Off,
    };
    let open = || -> Result<Vec<Box<dyn PointSource>>> {
        inputs
            .iter()
            .enumerate()
            .map(|(index, input)| {
                let source = source_name.clone().map(|name| (name, index as f32));
                let source = OctreeSource::new(input.clone(), &set, source)?;
                Ok(Box::new(source) as Box<dyn PointSource>)
            })
            .collect()
    };
    let result = build_pool(opts.threads).and_then(|pool| {
        pool.install(|| {
            convert_sources(
                &convert,
                &open,
                set.clone(),
                Vec::new(),
                &descriptions,
                progress,
                cancel,
            )
        })
    });
    if result.is_err() {
        let _ = remove_existing(&partial);
    }
    // The converter's own wording for inputs that hold no point.
    result.map_err(|error| match error {
        Error::Source { detail, .. } if detail == "inputs contain no points" => nothing(),
        error => error,
    })
}
