use prost::Message;

use super::{Attribute, Node, Tensor, write_message};

// SAME-L uses 16 output tokens plus one control token per latent. The reference
// attends ±17 tokens; differential attention subtracts the second half (lambda 1).
const WINDOW: i64 = 17;
const BLOCK: i64 = 64;
const HEAD_DIM: i64 = 64;
const HEADS: i64 = 48;

pub(super) fn lower(graph: &mut Vec<u8>, input: &[String], output: &str) {
    let mut g = Graph {
        bytes: graph,
        prefix: output,
        next: 0,
    };
    let q = input[0].as_str();
    let zero = g.scalar(0);
    let one = g.scalar(1);
    let block = g.scalar(BLOCK);
    let radius = g.scalar(WINDOW);
    let shape = g.op("Shape", &[q]);
    let length = g.axis_op("Gather", &[&shape, &one], 0);
    let last = g.op("Sub", &[&length, &one]);

    // Gather a block of queries and a halo of keys/values. Unlike a dense N×N
    // mask, these batched MatMuls keep the memory linear in the audio duration.
    let starts = g.op("Range", &[&zero, &length, &block]);
    let starts = g.unsqueeze(&starts, 1);
    let query_offsets = g.ints(&(0..BLOCK).collect::<Vec<_>>());
    let halo_offsets = g.ints(&(-WINDOW..BLOCK + WINDOW).collect::<Vec<_>>());
    let qi = g.op("Add", &[&starts, &query_offsets]);
    let ki = g.op("Add", &[&starts, &halo_offsets]);
    let qi = g.op("Clip", &[&qi, &zero, &last]);
    let clipped_ki = g.op("Clip", &[&ki, &zero, &last]);
    let valid_key = g.op("Equal", &[&ki, &clipped_ki]);
    let qi_col = g.unsqueeze(&qi, 2);
    let ki_row = g.unsqueeze(&ki, 1);
    let diff = g.op("Sub", &[&qi_col, &ki_row]);
    let dist = g.op("Abs", &[&diff]);
    let within_window = g.op("LessOrEqual", &[&dist, &radius]);
    let valid_key = g.unsqueeze(&valid_key, 1);
    let mask = g.op("And", &[&valid_key, &within_window]);
    let mask = g.unsqueeze(&mask, 1);

    // [1, block count, heads, queries or keys, head dim], transposing K for QKᵀ.
    let q = g.gather_tokens(q, &qi, &[0, 1, 3, 2, 4]);
    let k = g.gather_tokens(&input[1], &clipped_ki, &[0, 1, 3, 4, 2]);
    let v = g.gather_tokens(&input[2], &clipped_ki, &[0, 1, 3, 2, 4]);
    let scale = g.float(0.125); // 1 / sqrt(64)
    let inf = g.float(f32::NEG_INFINITY);
    let logits = g.op("MatMul", &[&q, &k]);
    let logits = g.op("Mul", &[&logits, &scale]);
    let logits = g.op("Where", &[&mask, &logits, &inf]);
    let weights = g.axis_op("Softmax", &[&logits], -1);
    let attended = g.op("MatMul", &[&weights, &v]);

    let attended = g.transpose(&attended, &[0, 1, 3, 2, 4]);
    let shape = g.ints(&[1, -1, HEADS, HEAD_DIM]);
    let attended = g.op("Reshape", &[&attended, &shape]);
    let slice_start = g.ints(&[0]);
    let slice_end = g.unsqueeze(&length, 0);
    let slice_axis = g.ints(&[1]);
    let attended = g.op("Slice", &[&attended, &slice_start, &slice_end, &slice_axis]);
    let [first, second] = [g.name(), g.name()];
    g.emit(
        "Split",
        &[&attended],
        &[&first, &second],
        vec![Attribute::integer("axis", 2)],
    );
    g.emit("Sub", &[&first, &second], &[output], vec![]);
}

struct Graph<'a> {
    bytes: &'a mut Vec<u8>,
    prefix: &'a str,
    next: usize,
}

impl Graph<'_> {
    fn name(&mut self) -> String {
        self.next += 1;
        format!("{}_ff_{}", self.prefix, self.next)
    }

    fn emit(&mut self, op: &str, input: &[&str], output: &[&str], attributes: Vec<Attribute>) {
        let node = Node {
            op: op.into(),
            input: input.iter().map(|s| (*s).to_owned()).collect(),
            output: output.iter().map(|s| (*s).to_owned()).collect(),
            attributes,
            ..Node::default()
        };
        write_message(self.bytes, 1, &node.encode_to_vec());
    }

    fn node(&mut self, op: &str, input: &[&str], attributes: Vec<Attribute>) -> String {
        let name = self.name();
        self.emit(op, input, &[&name], attributes);
        name
    }

    fn op(&mut self, op: &str, input: &[&str]) -> String {
        self.node(op, input, vec![])
    }

    fn axis_op(&mut self, op: &str, input: &[&str], axis: i64) -> String {
        self.node(op, input, vec![Attribute::integer("axis", axis)])
    }

    fn unsqueeze(&mut self, input: &str, axis: i64) -> String {
        let axes = self.ints(&[axis]);
        self.op("Unsqueeze", &[input, &axes])
    }

    fn transpose(&mut self, input: &str, perm: &[i64]) -> String {
        self.node(
            "Transpose",
            &[input],
            vec![Attribute {
                name: "perm".into(),
                ints: perm.into(),
                kind: 7,
                ..Attribute::default()
            }],
        )
    }

    fn gather_tokens(&mut self, tensor: &str, indices: &str, perm: &[i64]) -> String {
        let tokens = self.axis_op("Gather", &[tensor, indices], 1);
        self.transpose(&tokens, perm)
    }

    fn tensor(&mut self, dims: Vec<i64>, data_type: i32, raw_data: Vec<u8>) -> String {
        self.node(
            "Constant",
            &[],
            vec![Attribute {
                name: "value".into(),
                kind: 4,
                tensor: Some(Tensor {
                    dims,
                    data_type,
                    raw_data,
                }),
                ..Attribute::default()
            }],
        )
    }

    fn ints(&mut self, values: &[i64]) -> String {
        self.tensor(
            vec![i64::try_from(values.len()).expect("only short constant vectors")],
            7,
            values.iter().flat_map(|x| x.to_le_bytes()).collect(),
        )
    }

    fn scalar(&mut self, value: i64) -> String {
        self.tensor(vec![], 7, value.to_le_bytes().into())
    }

    fn float(&mut self, value: f32) -> String {
        self.tensor(vec![], 1, value.to_le_bytes().into())
    }
}
