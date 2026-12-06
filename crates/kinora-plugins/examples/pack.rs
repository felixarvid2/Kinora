//! Wrap a plugin's core WebAssembly module (built with `wit-bindgen` for
//! `wasm32-unknown-unknown`) as the component Kinora loads:
//!
//! ```sh
//! cargo run -p kinora-plugins --example pack -- plugin_core.wasm plugin.wasm
//! ```
//!
//! The same as `wasm-tools component new`, without installing it.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("usage: pack <core module .wasm> <component .wasm>");
        std::process::exit(2);
    };
    let module = std::fs::read(input).unwrap_or_else(|e| {
        eprintln!("cannot read {input}: {e}");
        std::process::exit(1);
    });
    let component = wit_component::ComponentEncoder::default()
        .module(&module)
        .and_then(|e| e.validate(true).encode())
        .unwrap_or_else(|e| {
            eprintln!("{input} is not a plugin module: {e:#}");
            std::process::exit(1);
        });
    std::fs::write(output, component).unwrap_or_else(|e| {
        eprintln!("cannot write {output}: {e}");
        std::process::exit(1);
    });
}
