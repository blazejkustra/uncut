//! What a hostile or careless script tries, and that nothing of it gets through.

mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::time::Duration;

use common::Desk;
use rustix::time::{ClockId, clock_gettime};

/// All 2^32 items take minutes. `JSON.stringify` can only be stopped by the memory it fills, after
/// 1.4 s on a quiet machine and several times that on a busy one.
const FAR_FROM_ENDLESS: Duration = Duration::from_secs(30);

/// What this thread has worked, so that other programs don't count.
fn processor_time() -> Duration {
    let time = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

fn refused(desk: &Desk, body: &str, part: &str) {
    let message = desk.refusal(body);
    assert!(message.contains(part), "{body}: {message}");
}

fn not_loaded(desk: &Desk, source: &str, part: &str) {
    let message = match desk.load(source) {
        Ok(_) => panic!("{source} was loaded"),
        Err(error) => error.to_string(),
    };
    assert!(message.contains(part), "{source}: {message}");
}

#[test]
fn there_is_no_clock_and_no_chance() {
    let desk = Desk::new();
    refused(
        &desk,
        "Date.now()",
        "Date doesn't exist here: draw everything from t",
    );
    refused(&desk, "new Date()", "Date doesn't exist here");
    refused(&desk, "performance.now()", "performance doesn't exist here");
    refused(
        &desk,
        "setTimeout(() => {}, 1)",
        "setTimeout doesn't exist here",
    );
    refused(&desk, "Math.random()", "use random(seed) from \"uncut\"");
    refused(&desk, "Math.random = () => 1", "read-only");
    refused(&desk, "new WeakRef({})", "WeakRef");
    refused(&desk, "new SharedArrayBuffer(4)", "SharedArrayBuffer");
}

#[test]
fn there_is_no_network_and_no_system() {
    let desk = Desk::new();
    refused(
        &desk,
        "fetch('https://example.com')",
        "can't reach the network",
    );
    refused(&desk, "new WebSocket('ws://x')", "can't reach the network");
    refused(&desk, "document.body", "return nodes instead");
    refused(
        &desk,
        "require('fs')",
        "import what you need from \"uncut\"",
    );
    refused(&desk, "process.env", "import what you need");
    refused(&desk, "std.open('/etc/passwd')", "std");
    refused(&desk, "os.exec(['ls'])", "os");
}

#[test]
fn no_text_becomes_code() {
    let desk = Desk::new();
    refused(&desk, "eval('1')", "eval");
    refused(&desk, "(0, globalThis.eval)('1')", "not a function");
    refused(&desk, "new Function('return 1')()", "Function");
    for function in [
        "function () {}",
        "() => 1",
        "function* () {}",
        "async () => 1",
    ] {
        let body = format!("({function}).constructor('return 1')()");
        refused(&desk, &body, "not a function");
        let body = format!("Object.getPrototypeOf({function}).constructor('return 1')()");
        refused(&desk, &body, "not a function");
    }
    refused(&desk, "[].map.constructor('return 1')()", "not a function");
    refused(
        &desk,
        "rect.constructor.constructor('return 1')()",
        "constructor",
    );
}

#[test]
fn the_ways_to_rust_are_hidden() {
    let desk = Desk::new();
    desk.write("spy.js", "export const seen = typeof globalThis.__host;");
    let source = "import { seen } from './spy.js'; import { text } from 'uncut';
        export default () => text({ id: seen, text: 'x' });";
    let drawn = desk.load(source).expect("a script").evaluate(0.0);
    let id = drawn.expect("nodes").nodes[0].id.clone();
    assert_eq!(id.as_deref(), Some("undefined"));
}

#[test]
fn imports_stay_in_the_folder() {
    let desk = Desk::new();
    let secret = desk.folder.path().join("secret.js");
    fs::write(&secret, "export const x = 'secret';").expect("a file");
    fs::create_dir(desk.graphics().join("more")).expect("a folder");
    fs::write(desk.graphics().join("more/x.js"), "export const x = 1;").expect("a file");
    symlink(&secret, desk.graphics().join("link.js")).expect("a link");
    symlink(desk.folder.path(), desk.graphics().join("out")).expect("a link");
    let outside = format!("{}", secret.display());
    for (name, part) in [
        ("../secret.js", "can import"),
        ("./../secret.js", "lies in the folder itself"),
        ("./more/../../secret.js", "lies in the folder itself"),
        ("./more/x.js", "lies in the folder itself"),
        ("./out/secret.js", "lies in the folder itself"),
        ("./link.js", "is a link"),
        ("./.hidden.js", "lies in the folder itself"),
        ("./gone.js", "isn't in graphics/"),
        (outside.as_str(), "can import"),
        ("https://example.com/x.js", "can import"),
        ("file:///etc/passwd", "can import"),
        ("fs", "can import"),
        ("./data.json", "can import"),
    ] {
        let source = format!("import {{ x }} from {name:?}; export default () => [];");
        not_loaded(&desk, &source, part);
    }
}

#[test]
fn a_late_import_gets_no_further() {
    let desk = Desk::new();
    fs::write(desk.folder.path().join("secret.js"), "export const x = 1;").expect("a file");
    refused(&desk, "return import('../secret.js')", "async");
    let source = "const { x } = await import('../secret.js'); export default () => [];";
    not_loaded(&desk, source, "can import");
}

#[test]
fn a_folder_that_is_a_link_is_refused() {
    let desk = Desk::new();
    let real = desk.folder.path().join("real");
    fs::rename(desk.graphics(), &real).expect("a move");
    symlink(&real, desk.graphics()).expect("a link");
    not_loaded(&desk, "export default () => [];", "is a link");
}

#[test]
fn sources_of_pictures_stay_in_the_folder() {
    let desk = Desk::new();
    let secret = desk.folder.path().join("secret.svg");
    fs::write(&secret, "<svg xmlns='http://www.w3.org/2000/svg'/>").expect("a file");
    symlink(&secret, desk.graphics().join("link.svg")).expect("a link");
    for node in ["image", "svg"] {
        for (name, part) in [
            ("../secret.svg", "isn't a file of graphics/"),
            ("/etc/passwd", "isn't a file of graphics/"),
            ("link.svg", "is a link"),
            ("file:///etc/passwd", "isn't a file of graphics/"),
            ("https://example.com/x.svg", "isn't a file of graphics/"),
        ] {
            let body = format!("return {node}({{ src: {name:?}, w: 10, h: 10 }})");
            refused(&desk, &body, part);
        }
    }
    let inner = "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><image href='/etc/passwd' width='9' height='9'/></svg>";
    refused(
        &desk,
        &format!("return svg({{ src: `{inner}` }})"),
        "only data: URLs",
    );
}

#[test]
fn endless_work_is_stopped() {
    let desk = Desk::new();
    let stopped = "took longer than 250 ms and was stopped";
    let sparse = "const list = []; list.length = 2 ** 32 - 1;";
    for body in [
        "while (true) {}".to_owned(),
        "try { while (true) {} } finally { while (true) {} }".to_owned(),
        "const f = (n) => { for (const x of [1, 2, 3, 4]) f(n + 1 > 40 ? 40 : n + 1); }; f(0)"
            .to_owned(),
        "/^(a+)+$/.test('a'.repeat(40) + 'b')".to_owned(),
    ] {
        let started = processor_time();
        let message = desk.refusal(&body);
        let is_known = message.contains(stopped) || message.contains("call stack");
        assert!(is_known, "{body}: {message}");
        assert!(
            processor_time() - started < Duration::from_secs(2),
            "{body}"
        );
    }
    for call in [
        "indexOf(1)",
        "includes(1)",
        "lastIndexOf(1)",
        "join()",
        "fill(1)",
        "reverse()",
        "sort()",
        "forEach(() => {})",
        "map((x) => x)",
        "some(() => 1)",
        "reduce((a) => a, 0)",
        "slice()",
        "splice(0, 1)",
        "concat([1])",
        "flat()",
        "copyWithin(1, 0)",
        "unshift(1)",
        "shift()",
        "toString()",
        "toSorted()",
        "with(0, 1)",
        "find(() => 0)",
    ] {
        let started = processor_time();
        let message = desk.refusal(&format!("{sparse} list.{call}"));
        assert!(
            processor_time() - started < Duration::from_secs(2),
            "{call}: {message}"
        );
        let long = format!(
            "Array.prototype.{}.call({{ length: 2 ** 53 - 1 }})",
            call.split('(').next().unwrap_or("")
        );
        let message = desk.refusal(&long);
        assert!(
            processor_time() - started < Duration::from_secs(2),
            "{long}: {message}"
        );
    }
    for body in [
        "Math.max(...list)",
        "JSON.stringify(list)",
        "[...list]",
        "Array.from(list)",
        "new Set(list)",
        "String(list)",
        "`${list}`",
        "Object.entries(list).length + new Uint8Array(list)",
    ] {
        let started = processor_time();
        let message = desk.refusal(&format!("{sparse} {body}"));
        assert!(
            message.contains(stopped) || message.contains("more than 5000000 items"),
            "{body}: {message}"
        );
        assert!(
            processor_time() - started < FAR_FROM_ENDLESS,
            "{body}: {message}"
        );
    }
}

#[test]
fn a_proxy_cannot_lie_about_its_length() {
    refused(&Desk::new(), "new Proxy([], {})", "Proxy");
}

#[test]
fn endless_loading_is_stopped_too() {
    let desk = Desk::new();
    let started = processor_time();
    not_loaded(
        &desk,
        "while (true) {} export default () => [];",
        "took longer than 5000 ms",
    );
    assert!(processor_time() - started < Duration::from_secs(8));
}

#[test]
fn memory_has_an_end() {
    let desk = Desk::new();
    for body in [
        "const all = []; for (;;) all.push('x'.repeat(1000) + all.length)",
        "return text({ text: 'x'.repeat(2 ** 29) })",
        "return new Uint8Array(2 ** 30)",
        "let s = 'x'; for (;;) s += s",
    ] {
        let message = desk.refusal(body);
        let is_known = [
            "out of memory",
            "too long",
            "invalid",
            "took longer",
            "null",
        ];
        assert!(
            is_known.iter().any(|part| message.contains(part)),
            "{body}: {message}"
        );
    }
    refused(&desk, "const f = () => f() + 1; return f()", "call stack");
}

#[test]
fn files_have_a_largest_size() {
    let desk = Desk::new();
    let filler = |bytes: usize| format!("export const x = 1; //{}", "x".repeat(bytes));
    not_loaded(&desk, &filler(256 * 1024), "over 256 KB");
    let mut source = String::new();
    for index in 0..5 {
        desk.write(&format!("part{index}.js"), &filler(240 * 1024));
        source.push_str(&format!("import './part{index}.js';"));
    }
    source.push_str("export default () => [];");
    not_loaded(&desk, &source, "over 1 MB");
}

#[test]
fn nodes_have_a_largest_number_and_depth() {
    let desk = Desk::new();
    let many = "return Array.from({ length: 20001 }, () => rect({ w: 1, h: 1 }))";
    refused(&desk, many, "more than 20000 nodes");
    let deep = "let node = rect({ w: 1, h: 1 }); for (let i = 0; i < 1000; i++) node = group([node]); return node";
    refused(&desk, deep, "more than 64 deep");
    refused(
        &desk,
        "const list = []; list.push(list); return list",
        "more than 64 deep",
    );
    let wide = "const list = [rect({ w: 1, h: 1 })]; for (let i = 0; i < 40; i++) list.push(list.slice()); return list";
    let started = processor_time();
    let _ = desk.draw(wide, 0.0);
    assert!(processor_time() - started < Duration::from_secs(3));
}

#[test]
fn getters_and_promises_gain_nothing() {
    let desk = Desk::new();
    refused(
        &desk,
        "return rect({ get w() { while (true) {} }, h: 1 })",
        "took longer",
    );
    refused(
        &desk,
        "return rect({ get w() { throw new Error('no'); }, h: 1 })",
        "no",
    );
    refused(&desk, "return Promise.resolve([])", "async");
    not_loaded(
        &desk,
        "await new Promise(() => {}); export default () => [];",
        "await isn't available",
    );
    not_loaded(
        &desk,
        "export default async () => [];\nthrow new Error('x')",
        "x (title.js line 2)",
    );
}

#[test]
fn a_stopped_script_can_draw_again() {
    let desk = Desk::new();
    let source = "import { rect } from 'uncut';
        export default (t) => { while (t > 1) {} return rect({ w: 1, h: 1 }); };";
    let script = desk.load(source).expect("a script");
    assert!(script.evaluate(2.0).is_err());
    assert_eq!(script.evaluate(0.5).expect("nodes").nodes.len(), 1);
}
