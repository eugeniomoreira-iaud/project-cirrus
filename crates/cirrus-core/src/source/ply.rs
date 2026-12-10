//! PLY input. We parse PLY ourselves: `binary_little_endian` is the fast path
//! (Metashape and RealityCapture default), ASCII is a warned slow path, and
//! `binary_big_endian` is rejected. A PLY header carries no bounds, so
//! `SourceInfo::bbox` is always `None` and pass 1 must scan the file.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::{PointBatch, PointSource, SourceInfo};
use crate::{Error, Result};

const READ_BUF: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScalarType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl ScalarType {
    fn parse(s: &str) -> Option<ScalarType> {
        Some(match s {
            "char" | "int8" => ScalarType::I8,
            "uchar" | "uint8" => ScalarType::U8,
            "short" | "int16" => ScalarType::I16,
            "ushort" | "uint16" => ScalarType::U16,
            "int" | "int32" => ScalarType::I32,
            "uint" | "uint32" => ScalarType::U32,
            "float" | "float32" => ScalarType::F32,
            "double" | "float64" => ScalarType::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            ScalarType::I8 | ScalarType::U8 => 1,
            ScalarType::I16 | ScalarType::U16 => 2,
            ScalarType::I32 | ScalarType::U32 | ScalarType::F32 => 4,
            ScalarType::F64 => 8,
        }
    }

    fn is_integer(self) -> bool {
        !matches!(self, ScalarType::F32 | ScalarType::F64)
    }

    fn read_le(self, b: &[u8]) -> f64 {
        match self {
            ScalarType::I8 => b[0] as i8 as f64,
            ScalarType::U8 => f64::from(b[0]),
            ScalarType::I16 => f64::from(i16::from_le_bytes([b[0], b[1]])),
            ScalarType::U16 => f64::from(u16::from_le_bytes([b[0], b[1]])),
            ScalarType::I32 => f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            ScalarType::U32 => f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            ScalarType::F32 => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            ScalarType::F64 => f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
        }
    }
}

#[derive(Debug, Clone)]
enum Property {
    Scalar {
        name: String,
        ty: ScalarType,
    },
    List {
        count_ty: ScalarType,
        item_ty: ScalarType,
    },
}

#[derive(Debug, Clone)]
struct Element {
    name: String,
    count: u64,
    props: Vec<Property>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlyFormat {
    Ascii,
    BinaryLe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    X,
    Y,
    Z,
    R,
    G,
    B,
    Intensity,
    Nx,
    Ny,
    Nz,
    Extra(usize),
    Skip,
}

#[derive(Debug, Clone)]
struct PlyHeader {
    format: PlyFormat,
    elements: Vec<Element>,
    vertex: usize,
    roles: Vec<Field>,
    extra_names: Vec<String>,
    prop_offsets: Vec<usize>,
    scalar_record_size: usize,
    vertex_has_list: bool,
    pre_vertex_bytes: u64,
    pre_vertex_lines: u64,
    data_start: u64,
}

fn bad(path: &Path, offset: u64, detail: impl Into<String>) -> Error {
    Error::Source {
        file: PathBuf::from(path),
        offset,
        detail: detail.into(),
    }
}

fn next_line(
    path: &Path,
    rdr: &mut BufReader<File>,
    offset: &mut u64,
    line: &mut String,
) -> Result<()> {
    let mut bytes = Vec::new();
    let n = rdr.read_until(b'\n', &mut bytes).map_err(Error::Io)?;
    if n == 0 {
        return Err(bad(path, *offset, "unexpected end of file"));
    }
    let decoded = std::str::from_utf8(&bytes).map_err(|error| {
        bad(
            path,
            *offset + error.valid_up_to() as u64,
            "invalid UTF-8 in PLY text",
        )
    })?;
    line.clear();
    line.push_str(decoded);
    *offset += n as u64;
    Ok(())
}

fn parse_header(path: &Path, rdr: &mut BufReader<File>) -> Result<PlyHeader> {
    let mut offset = 0u64;
    let mut line = String::new();

    next_line(path, rdr, &mut offset, &mut line)?;
    if line.trim() != "ply" {
        return Err(bad(path, 0, "missing 'ply' magic"));
    }

    let mut format = None;
    let mut elements = Vec::new();
    loop {
        let line_start = offset;
        next_line(path, rdr, &mut offset, &mut line)?;
        let mut it = line.split_whitespace();
        let Some(keyword) = it.next() else { continue };
        match keyword {
            "comment" | "obj_info" => {}
            "format" => {
                let kind = it.next().unwrap_or("");
                let version = it.next().unwrap_or("");
                format = Some(match (kind, version) {
                    ("binary_little_endian", "1.0") => PlyFormat::BinaryLe,
                    ("ascii", "1.0") => PlyFormat::Ascii,
                    ("binary_big_endian", _) => {
                        return Err(bad(path, line_start, "big-endian PLY not supported"))
                    }
                    _ => {
                        return Err(bad(
                            path,
                            line_start,
                            format!("unsupported PLY format '{kind} {version}'"),
                        ))
                    }
                });
            }
            "element" => {
                let name = it.next().unwrap_or("").to_string();
                let count = it
                    .next()
                    .unwrap_or("")
                    .parse::<u64>()
                    .map_err(|_| bad(path, line_start, "invalid element count"))?;
                elements.push(Element {
                    name,
                    count,
                    props: Vec::new(),
                });
            }
            "property" => {
                let Some(element) = elements.last_mut() else {
                    return Err(bad(path, line_start, "property before any element"));
                };
                let first = it.next().unwrap_or("");
                if first == "list" {
                    let count_ty = ScalarType::parse(it.next().unwrap_or(""))
                        .ok_or_else(|| bad(path, line_start, "invalid list count type"))?;
                    if !count_ty.is_integer() {
                        return Err(bad(
                            path,
                            line_start,
                            "PLY list count type must be integral",
                        ));
                    }
                    let item_ty = ScalarType::parse(it.next().unwrap_or(""))
                        .ok_or_else(|| bad(path, line_start, "invalid list item type"))?;
                    it.next()
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| bad(path, line_start, "missing list property name"))?;
                    element.props.push(Property::List { count_ty, item_ty });
                } else {
                    let ty = ScalarType::parse(first).ok_or_else(|| {
                        bad(
                            path,
                            line_start,
                            format!("unsupported property type '{first}'"),
                        )
                    })?;
                    let name = it
                        .next()
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| bad(path, line_start, "missing property name"))?
                        .to_string();
                    element.props.push(Property::Scalar { name, ty });
                }
            }
            "end_header" => break,
            other => {
                return Err(bad(
                    path,
                    line_start,
                    format!("unexpected header keyword '{other}'"),
                ))
            }
        }
    }

    let format = format.ok_or_else(|| bad(path, 0, "missing PLY format line"))?;
    let data_start = offset;
    let vertex = elements
        .iter()
        .position(|e| e.name == "vertex")
        .ok_or_else(|| bad(path, 0, "no 'vertex' element"))?;

    let mut pre_vertex_bytes = 0u64;
    let mut pre_vertex_lines = 0u64;
    for element in &elements[..vertex] {
        pre_vertex_lines = pre_vertex_lines
            .checked_add(element.count)
            .ok_or_else(|| bad(path, 0, "pre-vertex line count overflows"))?;
        if format == PlyFormat::BinaryLe {
            let mut size = 0usize;
            for p in &element.props {
                match p {
                    Property::Scalar { ty, .. } => {
                        size = size
                            .checked_add(ty.size())
                            .ok_or_else(|| bad(path, 0, "element record size overflows"))?;
                    }
                    Property::List { .. } => {
                        return Err(bad(path, 0, "list element before vertex unsupported"))
                    }
                }
            }
            let bytes = element
                .count
                .checked_mul(size as u64)
                .ok_or_else(|| bad(path, 0, "pre-vertex byte count overflows"))?;
            pre_vertex_bytes = pre_vertex_bytes
                .checked_add(bytes)
                .ok_or_else(|| bad(path, 0, "pre-vertex byte count overflows"))?;
        }
    }

    let (roles, extra_names) = map_vertex_properties(&elements[vertex].props);
    let mut prop_offsets = Vec::with_capacity(elements[vertex].props.len());
    let mut scalar_record_size = 0usize;
    let mut vertex_has_list = false;
    for p in &elements[vertex].props {
        match p {
            Property::Scalar { ty, .. } => {
                prop_offsets.push(scalar_record_size);
                scalar_record_size = scalar_record_size
                    .checked_add(ty.size())
                    .ok_or_else(|| bad(path, 0, "vertex record size overflows"))?;
            }
            Property::List { .. } => {
                prop_offsets.push(usize::MAX);
                vertex_has_list = true;
            }
        }
    }

    if !roles.contains(&Field::X) || !roles.contains(&Field::Y) || !roles.contains(&Field::Z) {
        return Err(bad(path, 0, "vertex element lacks x, y or z"));
    }

    Ok(PlyHeader {
        format,
        elements,
        vertex,
        roles,
        extra_names,
        prop_offsets,
        scalar_record_size,
        vertex_has_list,
        pre_vertex_bytes,
        pre_vertex_lines,
        data_start,
    })
}

fn map_vertex_properties(props: &[Property]) -> (Vec<Field>, Vec<String>) {
    let mut roles = vec![Field::Skip; props.len()];
    let mut extra_names = Vec::new();
    for (i, p) in props.iter().enumerate() {
        let Property::Scalar { name, .. } = p else {
            continue;
        };
        roles[i] = match name.to_ascii_lowercase().as_str() {
            "x" => Field::X,
            "y" => Field::Y,
            "z" => Field::Z,
            "red" | "r" | "diffuse_red" => Field::R,
            "green" | "g" | "diffuse_green" => Field::G,
            "blue" | "b" | "diffuse_blue" => Field::B,
            "intensity" | "scalar_intensity" => Field::Intensity,
            "nx" => Field::Nx,
            "ny" => Field::Ny,
            "nz" => Field::Nz,
            _ => {
                extra_names.push(name.clone());
                Field::Extra(extra_names.len() - 1)
            }
        };
    }
    drop_incomplete_triple(&mut roles, [Field::R, Field::G, Field::B], "colour");
    drop_incomplete_triple(&mut roles, [Field::Nx, Field::Ny, Field::Nz], "normal");
    (roles, extra_names)
}

fn drop_incomplete_triple(roles: &mut [Field], triple: [Field; 3], what: &str) {
    let present = triple.iter().filter(|f| roles.contains(f)).count();
    if present == 0 || present == 3 {
        return;
    }
    log::warn!("PLY vertex element has an incomplete {what} triple; ignoring it");
    for role in roles.iter_mut() {
        if triple.contains(role) {
            *role = Field::Skip;
        }
    }
}

fn to_u16(ty: ScalarType, v: f64) -> u16 {
    match ty {
        ScalarType::U8 | ScalarType::I8 => (v.clamp(0.0, 255.0) as u16) * 257,
        ScalarType::F32 | ScalarType::F64 => (v.clamp(0.0, 1.0) * 65535.0).round() as u16,
        _ => v.clamp(0.0, 65535.0) as u16,
    }
}

#[derive(Debug)]
pub struct PlySource {
    path: PathBuf,
    info: SourceInfo,
    header: PlyHeader,
}

impl PlySource {
    pub fn open(path: &Path) -> Result<PlySource> {
        let file = File::open(path).map_err(Error::Io)?;
        let mut rdr = BufReader::with_capacity(READ_BUF, file);
        let header = parse_header(path, &mut rdr)?;
        if header.format == PlyFormat::Ascii {
            log::warn!("{}: ASCII PLY, slow path", path.display());
        }
        let info = SourceInfo {
            path: path.to_path_buf(),
            num_points: Some(header.elements[header.vertex].count),
            bbox: None,
            has_rgb: header.roles.contains(&Field::R),
            has_intensity: header.roles.contains(&Field::Intensity),
            has_normals: header.roles.contains(&Field::Nx),
            has_classification: false,
            extras: header.extra_names.clone(),
        };
        Ok(PlySource {
            path: path.to_path_buf(),
            info,
            header,
        })
    }

    fn new_batch(&self, cap: usize) -> PointBatch {
        PointBatch {
            xyz: Vec::with_capacity(cap),
            rgb: self.info.has_rgb.then(|| Vec::with_capacity(cap)),
            intensity: self.info.has_intensity.then(|| Vec::with_capacity(cap)),
            normals: self.info.has_normals.then(|| Vec::with_capacity(cap)),
            classification: None,
            extras: self
                .info
                .extras
                .iter()
                .map(|n| (n.clone(), Vec::with_capacity(cap)))
                .collect(),
        }
    }

    fn read_binary(
        &self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let h = &self.header;
        let record = h.scalar_record_size;
        let total = h.elements[h.vertex].count;
        let file = File::open(&self.path).map_err(Error::Io)?;
        let mut rdr = BufReader::with_capacity(READ_BUF, file);
        let mut offset = h.data_start;
        rdr.seek(SeekFrom::Start(offset)).map_err(Error::Io)?;
        skip_exact(&self.path, &mut rdr, h.pre_vertex_bytes, &mut offset)?;
        let buffer_size = record
            .checked_mul(batch_size)
            .ok_or_else(|| bad(&self.path, offset, "PLY batch buffer size overflows"))?;
        let mut buf = vec![0u8; buffer_size];
        let mut done = 0u64;
        while done < total {
            let n = ((total - done) as usize).min(batch_size);
            let want = n
                .checked_mul(record)
                .ok_or_else(|| bad(&self.path, offset, "PLY batch byte count overflows"))?;
            if h.vertex_has_list {
                for i in 0..n {
                    self.read_list_record(
                        &mut rdr,
                        &mut buf[i * record..(i + 1) * record],
                        &mut offset,
                    )?;
                }
            } else {
                let got = read_up_to(&mut rdr, &mut buf[..want])?;
                if got < want {
                    return Err(bad(
                        &self.path,
                        offset + got as u64,
                        format!("truncated PLY vertex data: wanted {want} bytes, read {got}"),
                    ));
                }
                offset += want as u64;
            }
            let mut batch = self.new_batch(n);
            for i in 0..n {
                self.decode_record(&buf[i * record..(i + 1) * record], &mut batch);
            }
            f(batch)?;
            done += n as u64;
        }
        Ok(())
    }

    fn read_list_record(
        &self,
        rdr: &mut BufReader<File>,
        record: &mut [u8],
        offset: &mut u64,
    ) -> Result<()> {
        let h = &self.header;
        for (i, p) in h.elements[h.vertex].props.iter().enumerate() {
            match p {
                Property::Scalar { ty, .. } => {
                    let at = h.prop_offsets[i];
                    let size = ty.size();
                    self.read_exact_at(rdr, &mut record[at..at + size], offset)?;
                }
                Property::List { count_ty, item_ty } => {
                    let mut head = [0u8; 8];
                    let cs = count_ty.size();
                    self.read_exact_at(rdr, &mut head[..cs], offset)?;
                    let count = count_ty.read_le(&head[..cs]);
                    if !(0.0..=f64::from(u32::MAX)).contains(&count) {
                        return Err(bad(&self.path, *offset, "invalid PLY list count"));
                    }
                    let skip = (count as u64)
                        .checked_mul(item_ty.size() as u64)
                        .ok_or_else(|| bad(&self.path, *offset, "PLY list byte count overflows"))?;
                    skip_exact(&self.path, rdr, skip, offset)?;
                }
            }
        }
        Ok(())
    }

    fn read_exact_at(
        &self,
        rdr: &mut BufReader<File>,
        buf: &mut [u8],
        offset: &mut u64,
    ) -> Result<()> {
        let got = read_up_to(rdr, buf)?;
        if got < buf.len() {
            return Err(bad(
                &self.path,
                *offset + got as u64,
                "truncated PLY vertex data",
            ));
        }
        *offset += buf.len() as u64;
        Ok(())
    }

    fn decode_record(&self, record: &[u8], batch: &mut PointBatch) {
        let h = &self.header;
        let mut xyz = [0f64; 3];
        let mut rgb = [0u16; 3];
        let mut normal = [0f32; 3];
        let mut intensity = 0u16;
        let mut extras = vec![0f32; h.extra_names.len()];
        for (i, p) in h.elements[h.vertex].props.iter().enumerate() {
            let Property::Scalar { ty, .. } = p else {
                continue;
            };
            if h.roles[i] == Field::Skip {
                continue;
            }
            let at = h.prop_offsets[i];
            let v = ty.read_le(&record[at..at + ty.size()]);
            assign(
                h.roles[i],
                *ty,
                v,
                &mut xyz,
                &mut rgb,
                &mut intensity,
                &mut normal,
                &mut extras,
            );
        }
        push_point(batch, xyz, rgb, intensity, normal, &extras);
    }

    fn read_ascii(
        &self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let h = &self.header;
        let total = h.elements[h.vertex].count;
        let file = File::open(&self.path).map_err(Error::Io)?;
        let mut rdr = BufReader::with_capacity(READ_BUF, file);
        let mut offset = h.data_start;
        rdr.seek(SeekFrom::Start(offset)).map_err(Error::Io)?;
        let mut line = String::new();
        for _ in 0..h.pre_vertex_lines {
            next_line(&self.path, &mut rdr, &mut offset, &mut line)?;
        }
        let mut done = 0u64;
        while done < total {
            let n = ((total - done) as usize).min(batch_size);
            let mut batch = self.new_batch(n);
            for _ in 0..n {
                let line_start = offset;
                next_line(&self.path, &mut rdr, &mut offset, &mut line)?;
                let mut cursor = 0;
                let mut xyz = [0f64; 3];
                let mut rgb = [0u16; 3];
                let mut normal = [0f32; 3];
                let mut intensity = 0u16;
                let mut extras = vec![0f32; h.extra_names.len()];
                for (i, p) in h.elements[h.vertex].props.iter().enumerate() {
                    match p {
                        Property::Scalar { ty, .. } => {
                            let v = parse_ascii_token(&line, &mut cursor, &self.path, line_start)?;
                            assign(
                                h.roles[i],
                                *ty,
                                v,
                                &mut xyz,
                                &mut rgb,
                                &mut intensity,
                                &mut normal,
                                &mut extras,
                            );
                        }
                        Property::List { .. } => {
                            let count =
                                parse_ascii_token(&line, &mut cursor, &self.path, line_start)?;
                            if !count.is_finite()
                                || count.fract() != 0.0
                                || !(0.0..=f64::from(u32::MAX)).contains(&count)
                            {
                                return Err(bad(&self.path, line_start, "invalid PLY list count"));
                            }
                            for _ in 0..count as u64 {
                                parse_ascii_token(&line, &mut cursor, &self.path, line_start)?;
                            }
                        }
                    }
                }
                push_point(&mut batch, xyz, rgb, intensity, normal, &extras);
            }
            f(batch)?;
            done += n as u64;
        }
        Ok(())
    }
}

impl PointSource for PlySource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn read_batches(
        &mut self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let batch_size = batch_size.max(1);
        match self.header.format {
            PlyFormat::BinaryLe => self.read_binary(batch_size, f),
            PlyFormat::Ascii => self.read_ascii(batch_size, f),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn assign(
    role: Field,
    ty: ScalarType,
    v: f64,
    xyz: &mut [f64; 3],
    rgb: &mut [u16; 3],
    intensity: &mut u16,
    normal: &mut [f32; 3],
    extras: &mut [f32],
) {
    match role {
        Field::X => xyz[0] = v,
        Field::Y => xyz[1] = v,
        Field::Z => xyz[2] = v,
        Field::R => rgb[0] = to_u16(ty, v),
        Field::G => rgb[1] = to_u16(ty, v),
        Field::B => rgb[2] = to_u16(ty, v),
        Field::Intensity => *intensity = to_u16(ty, v),
        Field::Nx => normal[0] = v as f32,
        Field::Ny => normal[1] = v as f32,
        Field::Nz => normal[2] = v as f32,
        Field::Extra(k) => extras[k] = v as f32,
        Field::Skip => {}
    }
}

fn push_point(
    batch: &mut PointBatch,
    xyz: [f64; 3],
    rgb: [u16; 3],
    intensity: u16,
    normal: [f32; 3],
    extras: &[f32],
) {
    batch.xyz.push(xyz);
    if let Some(dst) = batch.rgb.as_mut() {
        dst.push(rgb);
    }
    if let Some(dst) = batch.intensity.as_mut() {
        dst.push(intensity);
    }
    if let Some(dst) = batch.normals.as_mut() {
        dst.push(normal);
    }
    for (k, (_, values)) in batch.extras.iter_mut().enumerate() {
        values.push(extras[k]);
    }
}

fn read_up_to(rdr: &mut impl Read, buf: &mut [u8]) -> Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match rdr.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Error::Io(e)),
        }
    }
    Ok(filled)
}

fn skip_exact(
    path: &Path,
    rdr: &mut impl Read,
    mut remaining: u64,
    offset: &mut u64,
) -> Result<()> {
    let mut scratch = [0u8; 8192];
    while remaining > 0 {
        let want = remaining.min(scratch.len() as u64) as usize;
        let got = read_up_to(rdr, &mut scratch[..want])?;
        *offset = offset
            .checked_add(got as u64)
            .ok_or_else(|| bad(path, *offset, "PLY byte offset overflows"))?;
        if got < want {
            return Err(bad(path, *offset, "truncated PLY element data"));
        }
        remaining -= got as u64;
    }
    Ok(())
}

fn parse_ascii_token(line: &str, cursor: &mut usize, path: &Path, line_start: u64) -> Result<f64> {
    let bytes = line.as_bytes();
    while *cursor < bytes.len() && bytes[*cursor].is_ascii_whitespace() {
        *cursor += 1;
    }
    let start = *cursor;
    while *cursor < bytes.len() && !bytes[*cursor].is_ascii_whitespace() {
        *cursor += 1;
    }
    if start == *cursor {
        return Err(bad(
            path,
            line_start + start as u64,
            "too few values on PLY vertex line",
        ));
    }
    let token = &line[start..*cursor];
    token.parse::<f64>().map_err(|_| {
        bad(
            path,
            line_start + start as u64,
            format!("invalid PLY number '{token}'"),
        )
    })
}
