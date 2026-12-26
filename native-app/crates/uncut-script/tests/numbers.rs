//! Scripts get the same bits on every computer, and the same as Rust code does.

mod common;

use common::Desk;
use uncut_scene::NodeContent;

/// Of the list below, on a Mac. A server has to get the same.
const EXPECTED: &str = "3904834850 1374862228 3318281014 2652786473 274487875 3100636608 2320807575 572472119 3129250653 1043525886 1758695887 3312810169 2594244208 97918055 433161863 4164988174 2898689664 1573781906 3371172910 3741223963 508334915 561077716 73301506";
const STEPS: u32 = 4_000;

const SCRIPT: &str = "import { text } from 'uncut';
    const one = ['sin', 'cos', 'tan', 'asin', 'acos', 'atan', 'sinh', 'cosh', 'tanh', 'asinh', 'acosh',
        'atanh', 'exp', 'expm1', 'log', 'log1p', 'log2', 'log10', 'cbrt'];
    const two = ['atan2', 'pow', 'hypot'];
    const number = new Float64Array(1);
    const bits = new Uint32Array(number.buffer);
    const hashed = (values) => {
        let hash = 0x811c9dc5;
        for (const value of values) {
            number[0] = Number.isNaN(value) ? 0 : value;
            hash = Math.imul(hash ^ bits[0], 0x01000193) >>> 0;
            hash = Math.imul(hash ^ bits[1], 0x01000193) >>> 0;
        }
        return hash;
    };
    export const props = { steps: 0 };
    export default (t, { props }) => {
        const steps = Array.from({ length: props.steps }, (_, i) => i);
        const inputs = steps.map((i) => (i - props.steps / 2) * 0.0137);
        const names = [...one, ...two];
        const sums = names.map((name) => hashed(inputs.map((x) => Math[name](x, 1.7 + x / 9))));
        const raised = hashed(inputs.map((x) => Math.abs(x) ** (x / 7)));
        return text({ text: [...sums, raised].join(' ') });
    };";

fn hashed(values: impl Iterator<Item = f64>) -> u32 {
    values.fold(0x811c_9dc5, |hash, value| {
        let bits = if value.is_nan() { 0 } else { value.to_bits() };
        let half = |hash: u32, bits: u32| (hash ^ bits).wrapping_mul(0x0100_0193);
        half(half(hash, bits as u32), (bits >> 32) as u32)
    })
}

#[test]
fn numbers_have_the_same_bits_everywhere() {
    let desk = Desk::new();
    desk.write(
        "title.js",
        &SCRIPT.replace("steps: 0", &format!("steps: {STEPS}")),
    );
    let script = uncut_script::Script::load(
        desk.graphic(),
        desk.around(),
        desk.resolver.clone(),
        uncut_script::Patience::Export,
    );
    let drawn = script.expect("a script").evaluate(0.0).expect("nodes");
    let NodeContent::Text(text) = &drawn.nodes[0].content else {
        panic!("a text");
    };
    let inputs = || (0..STEPS).map(|i| (f64::from(i) - f64::from(STEPS) / 2.0) * 0.0137);
    let one: [fn(f64) -> f64; 19] = [
        libm::sin,
        libm::cos,
        libm::tan,
        libm::asin,
        libm::acos,
        libm::atan,
        libm::sinh,
        libm::cosh,
        libm::tanh,
        libm::asinh,
        libm::acosh,
        libm::atanh,
        libm::exp,
        libm::expm1,
        libm::log,
        libm::log1p,
        libm::log2,
        libm::log10,
        libm::cbrt,
    ];
    let own: Vec<String> = one
        .iter()
        .map(|function| hashed(inputs().map(function)).to_string())
        .collect();
    let given: Vec<&str> = text.text.split(' ').collect();
    assert_eq!(given.len(), 23);
    assert_eq!(given[..19], own, "Rust and JavaScript differ");
    let raised = hashed(inputs().map(|x| libm::pow(x.abs(), x / 7.0)));
    assert_eq!(given[22], raised.to_string(), "x ** y");
    assert_eq!(&*text.text, EXPECTED);
}
