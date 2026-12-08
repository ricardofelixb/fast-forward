use prost::Message;

use super::{Attribute, Node, cached, map_messages, rewrite};

const IDENTITY: &[u8] = b"\x0a\x08attended\x12\x05audio\x22\x08Identity\x32\x07comment";

fn model() -> Vec<u8> {
    let attention = Node {
        input: ["q", "k", "v"].map(str::to_owned).to_vec(),
        output: vec!["attended".to_owned()],
        op: "diff_attn_swa".to_owned(),
        domain: "samel".to_owned(),
        attributes: vec![Attribute::integer("num_heads", 24)],
    };
    let mut graph = Vec::new();
    super::write_message(&mut graph, 1, &attention.encode_to_vec());
    super::write_message(&mut graph, 1, IDENTITY);
    let mut model = Vec::new();
    super::write_message(&mut model, 7, &graph);
    model
}

#[test]
fn replaces_attention_without_reserializing_unrelated_nodes() {
    let model = model();
    let rewritten = rewrite(&model).unwrap();
    let mut nodes = Vec::new();
    map_messages(&rewritten, 7, |graph, out| {
        *out = map_messages(graph, 1, |bytes, _| {
            nodes.push(Node::decode(bytes)?);
            Ok(())
        })?;
        assert!(graph.ends_with(IDENTITY));
        Ok(())
    })
    .unwrap();
    assert!(nodes.iter().all(|node| node.domain.is_empty()));
    assert_eq!(nodes.iter().filter(|n| n.op == "MatMul").count(), 2);
    assert_eq!(nodes.iter().filter(|n| n.op == "Softmax").count(), 1);
    assert_eq!(nodes[nodes.len() - 2].output, ["attended"]);
    assert_eq!(nodes.last().unwrap().op, "Identity");
    assert!(rewrite(&rewritten).is_err());
    assert!(rewrite(&model[..model.len() - 1]).is_err());
}

#[test]
fn caches_by_source_digest_and_publishes_only_a_complete_rewrite() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("export.onnx");
    let hash = "a".repeat(64);
    let other_hash = "b".repeat(64);
    let model = model();
    std::fs::write(&source, &model).unwrap();
    let derived = cached(dir.path(), &source, &hash).unwrap();
    assert_eq!(std::fs::read(&derived).unwrap(), rewrite(&model).unwrap());
    std::fs::write(&source, b"bad graph").unwrap();
    assert_eq!(cached(dir.path(), &source, &hash).unwrap(), derived);
    assert!(cached(dir.path(), &source, &other_hash).is_err());
    assert_eq!(dir.path().read_dir().unwrap().count(), 2);
}
