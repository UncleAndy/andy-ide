//! Metadata preview for AI model weight files.
//!
//! Supported containers: `.safetensors`, `.gguf`, `.onnx` and `.basalt`.
//! The readers parse headers only: weights are skipped, never loaded into
//! memory, so even multi-gigabyte checkpoints preview quickly.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

const MAX_HEADER: u64 = 128 * 1024 * 1024;
const MAX_LISTED: usize = 400;
const MAX_META_SECTION: u64 = 64 * 1024 * 1024;

pub(super) fn is_model_path(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    matches!(
        extension.as_deref(),
        Some("safetensors" | "gguf" | "onnx" | "basalt")
    ) || has_model_magic(path)
}

fn has_model_magic(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut head = [0u8; 8];
    let Ok(read) = file.read(&mut head) else {
        return false;
    };
    read >= 4 && (&head[..4] == b"GGUF" || read >= 8 && &head == b"BASALTMF")
}

pub(super) fn model_preview(path: &Path, size: u64) -> Option<String> {
    if !is_model_path(path) {
        return None;
    }
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let result = match extension.as_str() {
        "safetensors" => parse_safetensors(path, size),
        "gguf" => parse_gguf(path, size),
        "onnx" => parse_onnx(path, size),
        "basalt" => parse_basalt(path, size),
        _ => parse_by_magic(path, size),
    };
    match result {
        Ok(text) => Some(text),
        Err(error) => Some(format!(
            "Model file ({size} bytes)\nCould not read model metadata: {error}"
        )),
    }
}

fn parse_by_magic(path: &Path, size: u64) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let mut head = [0u8; 8];
    let read = file.read(&mut head).map_err(|error| error.to_string())?;
    if read >= 4 && &head[..4] == b"GGUF" {
        parse_gguf(path, size)
    } else if read >= 8 && &head == b"BASALTMF" {
        parse_basalt(path, size)
    } else {
        Err("unknown model container".to_owned())
    }
}

fn format_count(value: u128) -> String {
    let text = value.to_string();
    let mut out = String::with_capacity(text.len() + text.len() / 3);
    for (index, ch) in text.chars().enumerate() {
        if index > 0 && (text.len() - index).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

fn human_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let value = bytes as f64;
    if value >= GIB {
        format!("{:.2} GiB", value / GIB)
    } else if value >= MIB {
        format!("{:.2} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.2} KiB", value / KIB)
    } else {
        format!("{bytes} bytes")
    }
}

fn format_shape(shape: &[u64]) -> String {
    let parts: Vec<String> = shape.iter().map(|dim| dim.to_string()).collect();
    format!("[{}]", parts.join(" × "))
}

// ---------------------------------------------------------------------------
// safetensors
// ---------------------------------------------------------------------------

fn parse_safetensors(path: &Path, size: u64) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let mut length = [0u8; 8];
    file.read_exact(&mut length)
        .map_err(|error| error.to_string())?;
    let header_len = u64::from_le_bytes(length);
    if header_len == 0 || header_len > MAX_HEADER {
        return Err(format!("unreasonable header length {header_len}"));
    }
    let mut header = vec![0u8; header_len as usize];
    file.read_exact(&mut header)
        .map_err(|error| error.to_string())?;
    let json: Value = serde_json::from_slice(&header)
        .map_err(|error| format!("the header is not valid JSON: {error}"))?;
    let object = json
        .as_object()
        .ok_or_else(|| "the header is not a JSON object".to_owned())?;
    let mut tensors = Vec::new();
    let mut total_parameters: u128 = 0;
    let mut total_data: u64 = 0;
    let mut dtype_counts: BTreeMap<String, u64> = BTreeMap::new();
    for (name, value) in object {
        if name == "__metadata__" {
            continue;
        }
        let dtype = value
            .get("dtype")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        let shape: Vec<u64> = value
            .get("shape")
            .and_then(Value::as_array)
            .map(|dims| dims.iter().filter_map(Value::as_u64).collect::<Vec<u64>>())
            .unwrap_or_default();
        let parameters = shape
            .iter()
            .fold(1u128, |acc, dim| acc.saturating_mul(u128::from(*dim)));
        let offsets = value.get("data_offsets").and_then(Value::as_array);
        let bytes = offsets
            .and_then(|offsets| match (offsets.first(), offsets.get(1)) {
                (Some(start), Some(end)) => Some(
                    end.as_u64()
                        .unwrap_or(0)
                        .saturating_sub(start.as_u64().unwrap_or(0)),
                ),
                _ => None,
            })
            .unwrap_or(0);
        total_parameters = total_parameters.saturating_add(parameters);
        total_data = total_data.saturating_add(bytes);
        *dtype_counts.entry(dtype.clone()).or_insert(0) += 1;
        tensors.push(format!(
            "  {name}: {dtype} {} ({})",
            format_shape(&shape),
            human_bytes(bytes)
        ));
    }
    let mut out = format!("Safetensors model ({size} bytes)\n");
    out.push_str(&format!(
        "Header: {} bytes\nTensors: {}\nParameters: {}\nTensor data: {} ({total_data} bytes)\n",
        header_len,
        tensors.len(),
        format_count(total_parameters),
        human_bytes(total_data)
    ));
    if !dtype_counts.is_empty() {
        let dtypes: Vec<String> = dtype_counts
            .iter()
            .map(|(dtype, count)| format!("{dtype} ×{count}"))
            .collect();
        out.push_str(&format!("Dtypes: {}\n", dtypes.join(", ")));
    }
    if let Some(metadata) = object.get("__metadata__").and_then(Value::as_object) {
        out.push_str("\nMetadata:\n");
        for (key, value) in metadata {
            out.push_str(&format!("  {key}: {}\n", format_json_short(value, 0)));
        }
    }
    if !tensors.is_empty() {
        out.push_str("\nTensors:\n");
        for line in tensors.iter().take(MAX_LISTED) {
            out.push_str(line);
            out.push('\n');
        }
        if tensors.len() > MAX_LISTED {
            out.push_str(&format!(
                "  … {} more tensor(s)\n",
                tensors.len() - MAX_LISTED
            ));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// GGUF
// ---------------------------------------------------------------------------

fn read_bytes<R: Read>(reader: &mut R, len: usize) -> Result<Vec<u8>, String> {
    let mut buffer = vec![0u8; len];
    reader
        .read_exact(&mut buffer)
        .map_err(|error| error.to_string())?;
    Ok(buffer)
}

fn read_u8<R: Read>(reader: &mut R) -> Result<u8, String> {
    Ok(read_bytes(reader, 1)?[0])
}

fn read_u16<R: Read>(reader: &mut R) -> Result<u16, String> {
    let bytes: [u8; 2] = read_bytes(reader, 2)?
        .try_into()
        .map_err(|_| "short read".to_owned())?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u32<R: Read>(reader: &mut R) -> Result<u32, String> {
    let bytes: [u8; 4] = read_bytes(reader, 4)?
        .try_into()
        .map_err(|_| "short read".to_owned())?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64<R: Read>(reader: &mut R) -> Result<u64, String> {
    let bytes: [u8; 8] = read_bytes(reader, 8)?
        .try_into()
        .map_err(|_| "short read".to_owned())?;
    Ok(u64::from_le_bytes(bytes))
}

fn read_gguf_string<R: Read>(reader: &mut R) -> Result<String, String> {
    let len = read_u64(reader)?;
    if len > MAX_HEADER {
        return Err(format!("unreasonable string length {len}"));
    }
    let bytes = read_bytes(reader, len as usize)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn skip_gguf_value<R: Read>(reader: &mut R, kind: u32, depth: usize) -> Result<(), String> {
    if depth > 8 {
        return Err("GGUF metadata nesting is too deep".to_owned());
    }
    match kind {
        0 | 1 | 7 => {
            read_bytes(reader, 1)?;
        }
        2 | 3 => {
            read_bytes(reader, 2)?;
        }
        4..=6 => {
            read_bytes(reader, 4)?;
        }
        10..=12 => {
            read_bytes(reader, 8)?;
        }
        8 => {
            let len = read_u64(reader)?;
            skip_exact(reader, len)?;
        }
        9 => {
            let element_kind = read_u32(reader)?;
            let count = read_u64(reader)?;
            for _ in 0..count {
                skip_gguf_value(reader, element_kind, depth + 1)?;
            }
        }
        other => return Err(format!("unknown GGUF value type {other}")),
    }
    Ok(())
}

fn read_gguf_value<R: Read>(reader: &mut R, kind: u32, depth: usize) -> Result<String, String> {
    if depth > 8 {
        return Err("GGUF metadata nesting is too deep".to_owned());
    }
    match kind {
        0 => Ok(read_u8(reader)?.to_string()),
        1 => Ok((read_u8(reader)? as i8).to_string()),
        2 => Ok(read_u16(reader)?.to_string()),
        3 => Ok((read_u16(reader)? as i16).to_string()),
        4 => Ok(read_u32(reader)?.to_string()),
        5 => Ok((read_u32(reader)? as i32).to_string()),
        6 => {
            let value = f32::from_bits(read_u32(reader)?);
            Ok(value.to_string())
        }
        7 => Ok((read_u8(reader)? != 0).to_string()),
        8 => Ok(read_gguf_string(reader)?),
        9 => {
            let element_kind = read_u32(reader)?;
            let count = read_u64(reader)?;
            let preview_count = count.min(8);
            let mut previews = Vec::new();
            for index in 0..count {
                if index < preview_count {
                    previews.push(read_gguf_value(reader, element_kind, depth + 1)?);
                } else {
                    skip_gguf_value(reader, element_kind, depth + 1)?;
                }
            }
            if count <= preview_count {
                Ok(format!("[{}]", previews.join(", ")))
            } else {
                Ok(format!("[{count} items: {} …]", previews.join(", ")))
            }
        }
        10 => Ok(read_u64(reader)?.to_string()),
        11 => Ok((read_u64(reader)? as i64).to_string()),
        12 => {
            let value = f64::from_bits(read_u64(reader)?);
            Ok(value.to_string())
        }
        other => Err(format!("unknown GGUF value type {other}")),
    }
}

fn ggml_type_name(kind: u32) -> String {
    let name = match kind {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        6 => "Q5_0",
        7 => "Q5_1",
        8 => "Q8_0",
        9 => "Q8_1",
        10 => "Q2_K",
        11 => "Q3_K",
        12 => "Q4_K",
        13 => "Q5_K",
        14 => "Q6_K",
        15 => "Q8_K",
        16 => "IQ2_XXS",
        17 => "IQ2_XS",
        18 => "IQ3_XXS",
        19 => "IQ1_S",
        20 => "IQ4_NL",
        21 => "IQ3_S",
        22 => "IQ2_S",
        23 => "IQ4_XS",
        24 => "I8",
        25 => "I16",
        26 => "I32",
        27 => "I64",
        28 => "F64",
        29 => "IQ1_M",
        30 => "BF16",
        34 => "TQ1_0",
        35 => "TQ2_0",
        39 => "MXFP4",
        other => return format!("type {other}"),
    };
    name.to_owned()
}

fn parse_gguf(path: &Path, size: u64) -> Result<String, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(file);
    let mut magic = [0u8; 4];
    reader
        .read_exact(&mut magic)
        .map_err(|error| error.to_string())?;
    if &magic != b"GGUF" {
        return Err("not a GGUF file".to_owned());
    }
    let version = read_u32(&mut reader)?;
    if version < 2 {
        return Err(format!(
            "GGUF version {version} uses the old 32-bit header, which is not supported"
        ));
    }
    let tensor_count = read_u64(&mut reader)?;
    let kv_count = read_u64(&mut reader)?;
    let mut metadata = Vec::new();
    for _ in 0..kv_count {
        let key = read_gguf_string(&mut reader)?;
        let kind = read_u32(&mut reader)?;
        let value = read_gguf_value(&mut reader, kind, 0)?;
        metadata.push((key, value));
    }
    let mut tensors = Vec::new();
    let mut total_parameters: u128 = 0;
    let mut type_counts: BTreeMap<String, u64> = BTreeMap::new();
    for _ in 0..tensor_count {
        let name = read_gguf_string(&mut reader)?;
        let dimensions = read_u32(&mut reader)?;
        let mut shape = Vec::with_capacity(dimensions as usize);
        for _ in 0..dimensions {
            shape.push(read_u64(&mut reader)?);
        }
        let kind = read_u32(&mut reader)?;
        let offset = read_u64(&mut reader)?;
        let parameters = shape
            .iter()
            .fold(1u128, |acc, dim| acc.saturating_mul(u128::from(*dim)));
        total_parameters = total_parameters.saturating_add(parameters);
        let type_name = ggml_type_name(kind);
        *type_counts.entry(type_name.clone()).or_insert(0) += 1;
        tensors.push(format!(
            "  {name}: {type_name} {} ({}) @ {offset}",
            format_shape(&shape),
            format_count(parameters)
        ));
    }
    let mut out = format!("GGUF model ({size} bytes)\n");
    out.push_str(&format!(
        "GGUF version: {version}\nTensors: {tensor_count}\nParameters: {}\nMetadata entries: {kv_count}\n",
        format_count(total_parameters)
    ));
    if !type_counts.is_empty() {
        let types: Vec<String> = type_counts
            .iter()
            .map(|(kind, count)| format!("{kind} ×{count}"))
            .collect();
        out.push_str(&format!("Tensor types: {}\n", types.join(", ")));
    }
    if !metadata.is_empty() {
        out.push_str("\nMetadata:\n");
        for (key, value) in &metadata {
            out.push_str(&format!("  {key}: {value}\n"));
        }
    }
    if !tensors.is_empty() {
        out.push_str("\nTensors:\n");
        for line in tensors.iter().take(MAX_LISTED) {
            out.push_str(line);
            out.push('\n');
        }
        if tensors.len() > MAX_LISTED {
            out.push_str(&format!(
                "  … {} more tensor(s)\n",
                tensors.len() - MAX_LISTED
            ));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// ONNX (protobuf wire format, streaming)
// ---------------------------------------------------------------------------

fn skip_exact<R: Read>(reader: &mut R, mut len: u64) -> Result<(), String> {
    let mut buffer = [0u8; 8192];
    while len > 0 {
        let chunk = len.min(buffer.len() as u64) as usize;
        reader
            .read_exact(&mut buffer[..chunk])
            .map_err(|error| error.to_string())?;
        len -= chunk as u64;
    }
    Ok(())
}

fn read_varint<R: Read>(reader: &mut R) -> Result<Option<u64>, String> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        let mut byte = [0u8; 1];
        match reader.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(error) => return Err(error.to_string()),
        }
        let byte = byte[0];
        if shift >= 64 {
            return Err("protobuf varint is too long".to_owned());
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(Some(value));
        }
        shift += 7;
    }
}

fn read_varint_exact<R: Read>(reader: &mut R) -> Result<u64, String> {
    read_varint(reader)?.ok_or_else(|| "unexpected end of protobuf data".to_owned())
}

fn skip_protobuf_field<R: Read>(reader: &mut R, wire: u64, len: Option<u64>) -> Result<(), String> {
    match wire {
        0 => {
            read_varint_exact(reader)?;
        }
        1 => skip_exact(reader, 8)?,
        2 => {
            let len = len.ok_or_else(|| "missing length-delimited size".to_owned())?;
            skip_exact(reader, len)?;
        }
        5 => skip_exact(reader, 4)?,
        other => return Err(format!("unsupported protobuf wire type {other}")),
    }
    Ok(())
}

fn read_protobuf_string<R: Read>(reader: &mut R, len: u64) -> Result<String, String> {
    if len > MAX_HEADER {
        return Err(format!("unreasonable protobuf string length {len}"));
    }
    let bytes = read_bytes(reader, len as usize)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn onnx_dtype_name(code: i64) -> &'static str {
    match code {
        1 => "FLOAT",
        2 => "UINT8",
        3 => "INT8",
        4 => "UINT16",
        5 => "INT16",
        6 => "INT32",
        7 => "INT64",
        8 => "STRING",
        9 => "BOOL",
        10 => "FLOAT16",
        11 => "DOUBLE",
        12 => "UINT32",
        13 => "UINT64",
        14 => "COMPLEX64",
        15 => "COMPLEX128",
        16 => "BFLOAT16",
        17 => "FLOAT8E4M3FN",
        18 => "FLOAT8E4M3FNUZ",
        19 => "FLOAT8E5M2",
        20 => "FLOAT8E5M2FNUZ",
        21 => "UINT4",
        22 => "INT4",
        23 => "FLOAT4E2M1",
        _ => "UNKNOWN",
    }
}

#[derive(Default)]
struct OnnxModel {
    ir_version: Option<u64>,
    producer_name: String,
    producer_version: String,
    domain: String,
    model_version: Option<u64>,
    doc_string: String,
    opsets: Vec<(String, u64)>,
    metadata: Vec<(String, String)>,
    graph: Option<OnnxGraph>,
}

#[derive(Default)]
struct OnnxGraph {
    name: String,
    nodes: usize,
    node_types: BTreeMap<String, usize>,
    inputs: Vec<String>,
    outputs: Vec<String>,
    value_infos: usize,
    initializers: Vec<OnnxTensor>,
}

struct OnnxTensor {
    name: String,
    data_type: i64,
    dims: Vec<u64>,
    raw_bytes: u64,
    packed_bytes: u64,
}

fn parse_onnx(path: &Path, size: u64) -> Result<String, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(file);
    let model = parse_onnx_model(&mut reader)?;
    let mut out = format!("ONNX model ({size} bytes)\n");
    if let Some(ir_version) = model.ir_version {
        out.push_str(&format!("IR version: {ir_version}\n"));
    }
    if !model.producer_name.is_empty() {
        out.push_str(&format!("Producer: {}", model.producer_name));
        if !model.producer_version.is_empty() {
            out.push_str(&format!(" {}", model.producer_version));
        }
        out.push('\n');
    }
    if !model.domain.is_empty() {
        out.push_str(&format!("Domain: {}\n", model.domain));
    }
    if let Some(model_version) = model.model_version {
        out.push_str(&format!("Model version: {model_version}\n"));
    }
    if !model.doc_string.is_empty() {
        out.push_str(&format!("Description: {}\n", model.doc_string));
    }
    if !model.opsets.is_empty() {
        let opsets: Vec<String> = model
            .opsets
            .iter()
            .map(|(domain, version)| {
                if domain.is_empty() {
                    format!("ai.onnx {version}")
                } else {
                    format!("{domain} {version}")
                }
            })
            .collect();
        out.push_str(&format!("Opsets: {}\n", opsets.join(", ")));
    }
    if !model.metadata.is_empty() {
        out.push_str("\nMetadata:\n");
        for (key, value) in &model.metadata {
            out.push_str(&format!("  {key}: {value}\n"));
        }
    }
    if let Some(graph) = model.graph {
        out.push_str(&format!("\nGraph: {}\n", graph.name));
        out.push_str(&format!("Nodes: {}\n", graph.nodes));
        if !graph.node_types.is_empty() {
            let mut node_types: Vec<(String, usize)> = graph.node_types.into_iter().collect();
            node_types.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let summary: Vec<String> = node_types
                .iter()
                .take(12)
                .map(|(name, count)| format!("{name} ×{count}"))
                .collect();
            out.push_str(&format!("Node types: {}\n", summary.join(", ")));
        }
        if !graph.inputs.is_empty() {
            out.push_str("Inputs:\n");
            for input in &graph.inputs {
                out.push_str(&format!("  {input}\n"));
            }
        }
        if !graph.outputs.is_empty() {
            out.push_str("Outputs:\n");
            for output in &graph.outputs {
                out.push_str(&format!("  {output}\n"));
            }
        }
        if graph.value_infos > 0 {
            out.push_str(&format!("Value info entries: {}\n", graph.value_infos));
        }
        let total_parameters: u128 = graph
            .initializers
            .iter()
            .map(|tensor| {
                tensor
                    .dims
                    .iter()
                    .fold(1u128, |acc, dim| acc.saturating_mul(u128::from(*dim)))
            })
            .sum();
        let raw_bytes: u64 = graph
            .initializers
            .iter()
            .map(|tensor| tensor.raw_bytes)
            .sum();
        out.push_str(&format!(
            "Initializers: {} (parameters: {}, embedded data: {})\n",
            graph.initializers.len(),
            format_count(total_parameters),
            human_bytes(raw_bytes)
        ));
        for tensor in graph.initializers.iter().take(MAX_LISTED) {
            let dims: Vec<String> = tensor.dims.iter().map(|dim| dim.to_string()).collect();
            let dtype = onnx_dtype_name(tensor.data_type);
            let mut line = format!("  {}: {dtype}[{}]", tensor.name, dims.join(" × "));
            if tensor.raw_bytes > 0 {
                line.push_str(&format!(", {} raw data", human_bytes(tensor.raw_bytes)));
            } else if tensor.packed_bytes > 0 {
                line.push_str(&format!(
                    ", {} packed bytes",
                    human_bytes(tensor.packed_bytes)
                ));
            }
            out.push_str(&line);
            out.push('\n');
        }
        if graph.initializers.len() > MAX_LISTED {
            out.push_str(&format!(
                "  … {} more initializer(s)\n",
                graph.initializers.len() - MAX_LISTED
            ));
        }
    }
    Ok(out)
}

fn parse_onnx_model<R: Read>(reader: &mut R) -> Result<OnnxModel, String> {
    let mut model = OnnxModel::default();
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 0) => model.ir_version = Some(read_varint_exact(reader)?),
            (2, 2) => {
                let len = read_varint_exact(reader)?;
                model.producer_name = read_protobuf_string(reader, len)?;
            }
            (3, 2) => {
                let len = read_varint_exact(reader)?;
                model.producer_version = read_protobuf_string(reader, len)?;
            }
            (4, 2) => {
                let len = read_varint_exact(reader)?;
                model.domain = read_protobuf_string(reader, len)?;
            }
            (5, 0) => model.model_version = Some(read_varint_exact(reader)?),
            (6, 2) => {
                let len = read_varint_exact(reader)?;
                model.doc_string = read_protobuf_string(reader, len)?;
            }
            (7, 2) => {
                let len = read_varint_exact(reader)?;
                let mut graph = OnnxGraph::default();
                {
                    let mut sub = reader.by_ref().take(len);
                    parse_onnx_graph(&mut sub, &mut graph)?;
                }
                model.graph = Some(graph);
            }
            (8, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                let (domain, version) = parse_onnx_opset(&mut sub)?;
                model.opsets.push((domain, version));
            }
            (14, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                let (key, value) = parse_onnx_string_pair(&mut sub)?;
                model.metadata.push((key, value));
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok(model)
}

fn parse_onnx_opset<R: Read>(reader: &mut R) -> Result<(String, u64), String> {
    let mut domain = String::new();
    let mut version = 0u64;
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 2) => {
                let len = read_varint_exact(reader)?;
                domain = read_protobuf_string(reader, len)?;
            }
            (2, 0) => version = read_varint_exact(reader)?,
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok((domain, version))
}

fn parse_onnx_string_pair<R: Read>(reader: &mut R) -> Result<(String, String), String> {
    let mut key = String::new();
    let mut value = String::new();
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 2) => {
                let len = read_varint_exact(reader)?;
                key = read_protobuf_string(reader, len)?;
            }
            (2, 2) => {
                let len = read_varint_exact(reader)?;
                value = read_protobuf_string(reader, len)?;
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok((key, value))
}

fn parse_onnx_graph<R: Read>(reader: &mut R, graph: &mut OnnxGraph) -> Result<(), String> {
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                let op_type = parse_onnx_node(&mut sub)?;
                graph.nodes += 1;
                *graph.node_types.entry(op_type).or_insert(0) += 1;
            }
            (2, 2) => {
                let len = read_varint_exact(reader)?;
                graph.name = read_protobuf_string(reader, len)?;
            }
            (5, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                let tensor = parse_onnx_tensor(&mut sub)?;
                graph.initializers.push(tensor);
            }
            (11, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                graph.inputs.push(parse_onnx_value_info(&mut sub)?);
            }
            (12, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                graph.outputs.push(parse_onnx_value_info(&mut sub)?);
            }
            (13, 2) => {
                let len = read_varint_exact(reader)?;
                skip_exact(reader, len)?;
                graph.value_infos += 1;
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok(())
}

fn parse_onnx_node<R: Read>(reader: &mut R) -> Result<String, String> {
    let mut op_type = String::new();
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (4, 2) => {
                let len = read_varint_exact(reader)?;
                op_type = read_protobuf_string(reader, len)?;
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    if op_type.is_empty() {
        op_type = "(unnamed op)".to_owned();
    }
    Ok(op_type)
}

fn parse_onnx_tensor<R: Read>(reader: &mut R) -> Result<OnnxTensor, String> {
    let mut tensor = OnnxTensor {
        name: String::new(),
        data_type: 0,
        dims: Vec::new(),
        raw_bytes: 0,
        packed_bytes: 0,
    };
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 0) => tensor.dims.push(read_varint_exact(reader)?),
            (1, 2) => {
                let len = read_varint_exact(reader)?;
                let bytes = read_bytes(reader, len as usize)?;
                let mut index = 0usize;
                while index < bytes.len() {
                    let mut value = 0u64;
                    let mut shift = 0u32;
                    while index < bytes.len() {
                        let byte = bytes[index];
                        index += 1;
                        value |= u64::from(byte & 0x7f) << shift;
                        if byte & 0x80 == 0 {
                            break;
                        }
                        shift += 7;
                    }
                    tensor.dims.push(value);
                }
            }
            (2, 0) => tensor.data_type = read_varint_exact(reader)? as i64,
            (8, 2) => {
                let len = read_varint_exact(reader)?;
                tensor.name = read_protobuf_string(reader, len)?;
            }
            (9, 2) => {
                let len = read_varint_exact(reader)?;
                tensor.raw_bytes = tensor.raw_bytes.saturating_add(len);
                skip_exact(reader, len)?;
            }
            (4, 5) => skip_exact(reader, 4)?,
            (10, 1) => skip_exact(reader, 8)?,
            (5, 0) => {
                read_varint_exact(reader)?;
                tensor.packed_bytes = tensor.packed_bytes.saturating_add(4);
            }
            (7, 0) => {
                read_varint_exact(reader)?;
                tensor.packed_bytes = tensor.packed_bytes.saturating_add(8);
            }
            (11, 0) => {
                read_varint_exact(reader)?;
                tensor.packed_bytes = tensor.packed_bytes.saturating_add(8);
            }
            (4, 2) | (5, 2) | (6, 2) | (7, 2) | (10, 2) | (11, 2) => {
                let len = read_varint_exact(reader)?;
                tensor.packed_bytes = tensor.packed_bytes.saturating_add(len);
                skip_exact(reader, len)?;
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok(tensor)
}

fn parse_onnx_value_info<R: Read>(reader: &mut R) -> Result<String, String> {
    let mut name = String::new();
    let mut type_name = String::new();
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 2) => {
                let len = read_varint_exact(reader)?;
                name = read_protobuf_string(reader, len)?;
            }
            (2, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                type_name = parse_onnx_type(&mut sub)?;
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    if type_name.is_empty() {
        Ok(name)
    } else {
        Ok(format!("{name}: {type_name}"))
    }
}

fn parse_onnx_type<R: Read>(reader: &mut R) -> Result<String, String> {
    let mut type_name = String::new();
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                type_name = parse_onnx_tensor_type(&mut sub)?;
            }
            (4, 2) | (5, 2) | (8, 2) | (9, 2) => {
                let len = read_varint_exact(reader)?;
                skip_exact(reader, len)?;
                type_name = "complex".to_owned();
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok(type_name)
}

fn parse_onnx_tensor_type<R: Read>(reader: &mut R) -> Result<String, String> {
    let mut element_type = 0i64;
    let mut dims = Vec::new();
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 0) => element_type = read_varint_exact(reader)? as i64,
            (2, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                dims = parse_onnx_shape(&mut sub)?;
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok(format!(
        "{}[{}]",
        onnx_dtype_name(element_type),
        dims.join(" × ")
    ))
}

fn parse_onnx_shape<R: Read>(reader: &mut R) -> Result<Vec<String>, String> {
    let mut dims = Vec::new();
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 2) => {
                let len = read_varint_exact(reader)?;
                let mut sub = reader.by_ref().take(len);
                dims.push(parse_onnx_dim(&mut sub)?);
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok(dims)
}

fn parse_onnx_dim<R: Read>(reader: &mut R) -> Result<String, String> {
    let mut value = None;
    let mut param = None;
    while let Some(tag) = read_varint(reader)? {
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (1, 0) => value = Some(read_varint_exact(reader)?),
            (2, 2) => {
                let len = read_varint_exact(reader)?;
                param = Some(read_protobuf_string(reader, len)?);
            }
            (_, 2) => {
                let len = read_varint_exact(reader)?;
                skip_protobuf_field(reader, wire, Some(len))?;
            }
            (_, _) => skip_protobuf_field(reader, wire, None)?,
        }
    }
    Ok(match (value, param) {
        (Some(value), _) => value.to_string(),
        (None, Some(param)) if !param.is_empty() => param,
        _ => "?".to_owned(),
    })
}

// ---------------------------------------------------------------------------
// Basalt (.basalt)
// ---------------------------------------------------------------------------

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn format_json_short(value: &Value, depth: usize) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Array(items) => {
            if items.is_empty() {
                return "[]".to_owned();
            }
            if depth <= 1 && items.len() <= 6 {
                let preview: Vec<String> = items
                    .iter()
                    .map(|item| format_json_short(item, depth + 1))
                    .collect();
                format!("[{}]", preview.join(", "))
            } else {
                format!("[{} items]", items.len())
            }
        }
        Value::Object(map) => {
            if depth <= 1 && map.len() <= 6 {
                let preview: Vec<String> = map
                    .iter()
                    .map(|(key, value)| format!("{key}: {}", format_json_short(value, depth + 1)))
                    .collect();
                format!("{{{}}}", preview.join(", "))
            } else {
                format!("{{{} keys}}", map.len())
            }
        }
    }
}

fn read_basalt_meta(
    file: &mut File,
    entry: &BasaltSection,
    file_part: u8,
    file_len: u64,
) -> Option<Value> {
    if entry.part != file_part
        || entry.bytes == 0
        || entry.bytes > MAX_META_SECTION
        || entry.offset.saturating_add(entry.bytes) > file_len
    {
        return None;
    }
    file.seek(SeekFrom::Start(entry.offset)).ok()?;
    let mut bytes = vec![0u8; entry.bytes as usize];
    file.read_exact(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

struct BasaltSection {
    name: String,
    offset: u64,
    bytes: u64,
    sha256: [u8; 32],
    part: u8,
}

fn parse_basalt(path: &Path, size: u64) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let file_len = file.metadata().map_err(|error| error.to_string())?.len();
    let mut header = [0u8; 64];
    file.read_exact(&mut header)
        .map_err(|error| error.to_string())?;
    if &header[..8] != b"BASALTMF" {
        return Err("not a Basalt model file".to_owned());
    }
    let version = u32::from_le_bytes(header[8..12].try_into().unwrap());
    let section_count = u32::from_le_bytes(header[12..16].try_into().unwrap());
    let header_file_bytes = u64::from_le_bytes(header[16..24].try_into().unwrap());
    let part = header[24];
    let extra_parts = header[25];
    let pack_id = &header[32..64];
    if section_count > 511 {
        return Err(format!("unreasonable section count {section_count}"));
    }
    let mut sections = Vec::with_capacity(section_count as usize);
    for _ in 0..section_count {
        let mut record = [0u8; 128];
        file.read_exact(&mut record)
            .map_err(|error| error.to_string())?;
        let name_end = record[..64]
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(64);
        let name = String::from_utf8_lossy(&record[..name_end]).into_owned();
        let offset = u64::from_le_bytes(record[64..72].try_into().unwrap());
        let bytes = u64::from_le_bytes(record[72..80].try_into().unwrap());
        let mut sha256 = [0u8; 32];
        sha256.copy_from_slice(&record[80..112]);
        let section_part = record[112];
        sections.push(BasaltSection {
            name,
            offset,
            bytes,
            sha256,
            part: section_part,
        });
    }
    let mut out = format!("Basalt model file ({size} bytes)\n");
    out.push_str(&format!(
        "Format version: {version}\nSections: {section_count}\n"
    ));
    if part == 0 && extra_parts == 0 {
        out.push_str("Pack: single file\n");
    } else {
        out.push_str(&format!(
            "Pack: part {} of {}\n",
            u16::from(part) + 1,
            u16::from(extra_parts) + 1
        ));
    }
    if pack_id.iter().any(|byte| *byte != 0) {
        out.push_str(&format!("Pack id: {}\n", hex_bytes(pack_id)));
    }
    out.push_str(&format!("Header file size: {header_file_bytes} bytes\n"));
    out.push_str("\nSections:\n");
    for section in &sections {
        out.push_str(&format!(
            "  {}: {} bytes, part {}, offset {}, sha256 {}…\n",
            section.name,
            format_count(u128::from(section.bytes)),
            u16::from(section.part) + 1,
            section.offset,
            hex_bytes(&section.sha256[..6])
        ));
    }
    if let Some(meta_entry) = sections.iter().find(|section| section.name == "meta") {
        if let Some(meta) = read_basalt_meta(&mut file, meta_entry, part, file_len) {
            out.push_str("\nMetadata (meta section):\n");
            if let Some(object) = meta.as_object() {
                for key in ["format", "version", "name"] {
                    if let Some(value) = object.get(key) {
                        out.push_str(&format!("  {key}: {}\n", format_json_short(value, 0)));
                    }
                }
                if let Some(gguf_kv) = object.get("gguf_kv").and_then(Value::as_object) {
                    out.push_str(&format!("  GGUF metadata ({} entries):\n", gguf_kv.len()));
                    for (key, value) in gguf_kv {
                        out.push_str(&format!("    {key}: {}\n", format_json_short(value, 1)));
                    }
                }
                if let Some(tensors) = object.get("tensors").and_then(Value::as_object) {
                    let mut total_parameters: u128 = 0;
                    let mut type_counts: BTreeMap<String, u64> = BTreeMap::new();
                    let mut listed = 0usize;
                    out.push_str(&format!("  Tensors: {}\n", tensors.len()));
                    for (name, tensor) in tensors {
                        let tensor_type = tensor
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .to_owned();
                        let shape: Vec<u64> = tensor
                            .get("shape")
                            .and_then(Value::as_array)
                            .map(|dims| dims.iter().filter_map(Value::as_u64).collect())
                            .unwrap_or_default();
                        let parameters = shape
                            .iter()
                            .fold(1u128, |acc, dim| acc.saturating_mul(u128::from(*dim)));
                        total_parameters = total_parameters.saturating_add(parameters);
                        *type_counts.entry(tensor_type.clone()).or_insert(0) += 1;
                        if listed < MAX_LISTED {
                            listed += 1;
                            let section =
                                tensor.get("section").and_then(Value::as_str).unwrap_or("?");
                            out.push_str(&format!(
                                "    {name}: {tensor_type} {} ({} parameters, section {section})\n",
                                format_shape(&shape),
                                format_count(parameters)
                            ));
                        }
                    }
                    out.push_str(&format!(
                        "  Parameters: {}\n",
                        format_count(total_parameters)
                    ));
                    let types: Vec<String> = type_counts
                        .iter()
                        .map(|(kind, count)| format!("{kind} ×{count}"))
                        .collect();
                    if !types.is_empty() {
                        out.push_str(&format!("  Tensor types: {}\n", types.join(", ")));
                    }
                    if tensors.len() > MAX_LISTED {
                        out.push_str(&format!(
                            "    … {} more tensor(s)\n",
                            tensors.len() - MAX_LISTED
                        ));
                    }
                }
                for (key, value) in object {
                    if matches!(
                        key.as_str(),
                        "format" | "version" | "name" | "gguf_kv" | "tensors"
                    ) {
                        continue;
                    }
                    out.push_str(&format!("  {key}: {}\n", format_json_short(value, 0)));
                }
            } else {
                out.push_str(&format!("  {}\n", format_json_short(&meta, 0)));
            }
        } else if meta_entry.part != part {
            out.push_str(&format!(
                "\nMetadata section is stored in part {}.\n",
                u16::from(meta_entry.part) + 1
            ));
        } else {
            out.push_str("\nThe meta section could not be read.\n");
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_safetensors(path: &Path) {
        let header = r#"{"__metadata__":{"format":"pt"},"a":{"dtype":"F32","shape":[2,2],"data_offsets":[0,16]},"b":{"dtype":"F16","shape":[4],"data_offsets":[16,24]}}"#;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(header.len() as u64).to_le_bytes());
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend_from_slice(&[0u8; 24]);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn safetensors_lists_tensors_shapes_and_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.safetensors");
        write_safetensors(&path);
        let text = model_preview(&path, std::fs::metadata(&path).unwrap().len()).unwrap();
        assert!(text.contains("Safetensors model"), "{text}");
        assert!(text.contains("Tensors: 2"), "{text}");
        assert!(text.contains("Parameters: 8"), "{text}");
        assert!(text.contains("a: F32 [2 × 2]"), "{text}");
        assert!(text.contains("b: F16 [4]"), "{text}");
        assert!(text.contains("format: pt"), "{text}");
    }

    fn gguf_string(out: &mut Vec<u8>, text: &str) {
        out.extend_from_slice(&(text.len() as u64).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    }

    fn write_gguf(path: &Path) {
        let mut out = Vec::new();
        out.extend_from_slice(b"GGUF");
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&1u64.to_le_bytes()); // tensors
        out.extend_from_slice(&2u64.to_le_bytes()); // metadata entries
        gguf_string(&mut out, "general.architecture");
        out.extend_from_slice(&8u32.to_le_bytes()); // string
        gguf_string(&mut out, "llama");
        gguf_string(&mut out, "llama.context_length");
        out.extend_from_slice(&4u32.to_le_bytes()); // uint32
        out.extend_from_slice(&4096u32.to_le_bytes());
        gguf_string(&mut out, "blk.0.attn_q.weight");
        out.extend_from_slice(&2u32.to_le_bytes()); // 2 dims
        out.extend_from_slice(&2u64.to_le_bytes());
        out.extend_from_slice(&4u64.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // F32
        out.extend_from_slice(&0u64.to_le_bytes()); // offset
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn gguf_lists_architecture_metadata_and_tensors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.gguf");
        write_gguf(&path);
        let text = model_preview(&path, std::fs::metadata(&path).unwrap().len()).unwrap();
        assert!(text.contains("GGUF version: 3"), "{text}");
        assert!(text.contains("general.architecture: llama"), "{text}");
        assert!(text.contains("llama.context_length: 4096"), "{text}");
        assert!(text.contains("blk.0.attn_q.weight: F32 [2 × 4]"), "{text}");
        assert!(text.contains("Parameters: 8"), "{text}");
    }

    fn pb_varint(out: &mut Vec<u8>, mut value: u64) {
        loop {
            let mut byte = (value & 0x7f) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if value == 0 {
                break;
            }
        }
    }

    fn pb_field_varint(out: &mut Vec<u8>, field: u64, value: u64) {
        pb_varint(out, field << 3);
        pb_varint(out, value);
    }

    fn pb_field_bytes(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
        pb_varint(out, (field << 3) | 2);
        pb_varint(out, bytes.len() as u64);
        out.extend_from_slice(bytes);
    }

    fn write_onnx(path: &Path) {
        let mut graph = Vec::new();
        // graph name
        pb_field_bytes(&mut graph, 2, b"main");
        // one node: op_type Relu (field 4)
        let mut node = Vec::new();
        pb_field_bytes(&mut node, 4, b"Relu");
        pb_field_bytes(&mut graph, 1, &node);
        // input: name "x", tensor type float [1, 3]
        let mut dim1 = Vec::new();
        pb_field_bytes(&mut dim1, 2, b"batch");
        let mut dim2 = Vec::new();
        pb_field_varint(&mut dim2, 1, 3);
        let mut shape = Vec::new();
        pb_field_bytes(&mut shape, 1, &dim1);
        pb_field_bytes(&mut shape, 1, &dim2);
        let mut tensor_type = Vec::new();
        pb_field_varint(&mut tensor_type, 1, 1); // FLOAT
        pb_field_bytes(&mut tensor_type, 2, &shape);
        let mut type_proto = Vec::new();
        pb_field_bytes(&mut type_proto, 1, &tensor_type);
        let mut input = Vec::new();
        pb_field_bytes(&mut input, 1, b"x");
        pb_field_bytes(&mut input, 2, &type_proto);
        pb_field_bytes(&mut graph, 11, &input);
        // initializer: name "w", float [3, 3], raw_data 36 bytes
        let mut init = Vec::new();
        pb_field_varint(&mut init, 1, 3);
        pb_field_varint(&mut init, 1, 3);
        pb_field_varint(&mut init, 2, 1);
        pb_field_bytes(&mut init, 8, b"w");
        pb_field_bytes(&mut init, 9, &[0u8; 36]);
        pb_field_bytes(&mut graph, 5, &init);
        // output: same type but name "y"
        let mut output = Vec::new();
        pb_field_bytes(&mut output, 1, b"y");
        pb_field_bytes(&mut output, 2, &type_proto);
        pb_field_bytes(&mut graph, 12, &output);

        let mut model = Vec::new();
        pb_field_varint(&mut model, 1, 8); // ir_version
        pb_field_bytes(&mut model, 2, b"test-producer");
        pb_field_bytes(&mut model, 3, b"1.0");
        let mut opset = Vec::new();
        pb_field_varint(&mut opset, 2, 17);
        pb_field_bytes(&mut model, 8, &opset);
        let mut meta = Vec::new();
        pb_field_bytes(&mut meta, 1, b"author");
        pb_field_bytes(&mut meta, 2, b"andy");
        pb_field_bytes(&mut model, 14, &meta);
        pb_field_bytes(&mut model, 7, &graph);
        std::fs::write(path, model).unwrap();
    }

    #[test]
    fn onnx_lists_graph_inputs_outputs_and_initializers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.onnx");
        write_onnx(&path);
        let text = model_preview(&path, std::fs::metadata(&path).unwrap().len()).unwrap();
        assert!(text.contains("ONNX model"), "{text}");
        assert!(text.contains("IR version: 8"), "{text}");
        assert!(text.contains("Producer: test-producer 1.0"), "{text}");
        assert!(text.contains("Opsets: ai.onnx 17"), "{text}");
        assert!(text.contains("Graph: main"), "{text}");
        assert!(text.contains("Nodes: 1"), "{text}");
        assert!(text.contains("Node types: Relu ×1"), "{text}");
        assert!(text.contains("x: FLOAT[batch × 3]"), "{text}");
        assert!(text.contains("y: FLOAT[batch × 3]"), "{text}");
        assert!(
            text.contains("w: FLOAT[3 × 3], 36 bytes raw data"),
            "{text}"
        );
        assert!(text.contains("author: andy"), "{text}");
    }

    fn write_basalt(path: &Path) {
        let meta = br#"{"format":"basalt","version":2,"name":"demo","gguf_kv":{"general.architecture":"llama","llama.context_length":4096},"tensors":{"a":{"type":"F32","shape":[2,2],"section":"gguf"}}}"#;
        let offset = 4096u64;
        let mut bytes = vec![0u8; offset as usize + meta.len()];
        let mut header = [0u8; 64];
        header[..8].copy_from_slice(b"BASALTMF");
        header[8..12].copy_from_slice(&2u32.to_le_bytes());
        header[12..16].copy_from_slice(&1u32.to_le_bytes());
        header[16..24].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        header[24] = 0;
        // sections table starts at 64
        bytes[..64].copy_from_slice(&header);
        let mut section = [0u8; 128];
        section[..4].copy_from_slice(b"meta");
        section[64..72].copy_from_slice(&offset.to_le_bytes());
        section[72..80].copy_from_slice(&(meta.len() as u64).to_le_bytes());
        section[112] = 0;
        bytes[64..192].copy_from_slice(&section);
        bytes[offset as usize..].copy_from_slice(meta);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn basalt_lists_sections_and_the_meta_summary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.basalt");
        write_basalt(&path);
        let text = model_preview(&path, std::fs::metadata(&path).unwrap().len()).unwrap();
        assert!(text.contains("Basalt model file"), "{text}");
        assert!(text.contains("Format version: 2"), "{text}");
        assert!(text.contains("meta:"), "{text}");
        assert!(text.contains("name: demo"), "{text}");
        assert!(text.contains("general.architecture: llama"), "{text}");
        assert!(text.contains("Tensors: 1"), "{text}");
        assert!(
            text.contains("a: F32 [2 × 2] (4 parameters, section gguf)"),
            "{text}"
        );
    }
}
