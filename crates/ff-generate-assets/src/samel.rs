//! Lower the official SAME-L decoder's `TensorRT` attention op to standard ONNX.
#![forbid(unsafe_code)]

mod attention;
#[cfg(test)]
#[path = "samel/tests/graph.rs"]
mod tests;

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};
use prost::{
    Message,
    encoding::{
        DecodeContext, WireType, decode_key, decode_varint, encode_key, encode_varint, skip_field,
    },
};

// Bump when the derived graph changes to invalidate existing cache entries.
const REWRITE_VERSION: u32 = 1;

/// Return a standard ONNX decoder derived from a verified official SAME-L export.
///
/// The caller must hold the model cache lock and verify `source` against `sha256`.
///
/// # Errors
/// Returns an error if the rewrite cannot be created or stored in `dir`.
pub(super) fn cached(dir: &Path, source: &Path, sha256: &str) -> Result<PathBuf> {
    ensure!(
        sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid SAME-L SHA-256"
    );
    let path = dir.join(format!("decoder-{sha256}-v{REWRITE_VERSION}.onnx"));
    if !path.try_exists()? {
        let bytes = rewrite(&fs::read(source)?)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(&path)?;
    }
    Ok(path)
}

fn rewrite(source: &[u8]) -> Result<Vec<u8>> {
    let mut replaced = 0;
    let rewritten = map_messages(source, 7, |graph, model| {
        let graph = map_messages(graph, 1, |bytes, graph| {
            let mut node = Node::decode(bytes)?;
            if node.domain != "samel" {
                write_message(graph, 1, bytes);
                return Ok(());
            }
            ensure!(
                node.op == "diff_attn_swa"
                    && node.input.len() == 3
                    && node.output.len() == 1
                    && node.attributes == [Attribute::integer("num_heads", 24)],
                "unsupported SAME-L attention signature"
            );
            let output = node.output.remove(0);
            attention::lower(graph, &node.input, &output);
            replaced += 1;
            Ok(())
        })?;
        write_message(model, 7, &graph);
        Ok(())
    })?;
    ensure!(replaced > 0, "no SAME-L attention nodes found");
    Ok(rewritten)
}

// ModelProto.graph and GraphProto.node are length-delimited. Keep the other wire
// fields opaque, rather than maintaining a second ONNX schema or parsing weights.
fn map_messages(
    mut src: &[u8],
    field: u32,
    mut map: impl FnMut(&[u8], &mut Vec<u8>) -> Result<()>,
) -> Result<Vec<u8>> {
    // Reserve room for the attention subgraphs without doubling a gigabyte buffer.
    let mut dst = Vec::with_capacity(src.len().saturating_add(256 * 1024));
    while !src.is_empty() {
        let start = src;
        let (tag, wire) = decode_key(&mut src)?;
        if tag == field {
            ensure!(
                wire == WireType::LengthDelimited,
                "expected ONNX submessage"
            );
            let len = usize::try_from(decode_varint(&mut src)?)?;
            let (message, rest) = src
                .split_at_checked(len)
                .ok_or_else(|| anyhow::anyhow!("truncated ONNX submessage"))?;
            map(message, &mut dst)?;
            src = rest;
        } else {
            skip_field(wire, tag, &mut src, DecodeContext::default())?;
            dst.extend_from_slice(&start[..start.len() - src.len()]);
        }
    }
    Ok(dst)
}

fn write_message(dst: &mut Vec<u8>, tag: u32, msg: &[u8]) {
    encode_key(tag, WireType::LengthDelimited, dst);
    encode_varint(msg.len() as u64, dst);
    dst.extend_from_slice(msg);
}

#[derive(Clone, PartialEq, Message)]
struct Node {
    #[prost(string, repeated, tag = "1")]
    input: Vec<String>,
    #[prost(string, repeated, tag = "2")]
    output: Vec<String>,
    #[prost(string, tag = "4")]
    op: String,
    #[prost(message, repeated, tag = "5")]
    attributes: Vec<Attribute>,
    #[prost(string, tag = "7")]
    domain: String,
}

#[derive(Clone, PartialEq, Message)]
struct Attribute {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(int64, optional, tag = "3")]
    int: Option<i64>,
    #[prost(message, optional, tag = "5")]
    tensor: Option<Tensor>,
    #[prost(int64, repeated, packed = "false", tag = "8")]
    ints: Vec<i64>,
    #[prost(int32, tag = "20")]
    kind: i32,
}

impl Attribute {
    fn integer(name: &str, value: i64) -> Self {
        Self {
            name: name.into(),
            int: Some(value),
            kind: 2,
            ..Self::default()
        }
    }
}

#[derive(Clone, PartialEq, Message)]
struct Tensor {
    #[prost(int64, repeated, packed = "false", tag = "1")]
    dims: Vec<i64>,
    #[prost(int32, tag = "2")]
    data_type: i32,
    #[prost(bytes, tag = "9")]
    raw_data: Vec<u8>,
}
