//! A print's drawing (#95), as POP stores it, from a G-code file:
//! `cargo run -p pop-gcode --example draw -- in.gcode out.drawing`.
//! For the frame-rate bench (tools/drawing-bench), and to look at one.

use pop_gcode::drawing::{Drawing, Limits};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("usage: draw IN.gcode OUT.drawing");
        std::process::exit(2);
    };
    let gcode = std::fs::read(input).unwrap_or_else(|e| panic!("{input}: {e}"));
    let d = Drawing::read(&gcode, Limits::default()).unwrap_or_else(|e| panic!("{input}: {e}"));
    let bytes = d.encode();
    std::fs::write(output, &bytes).unwrap_or_else(|e| panic!("{output}: {e}"));
    println!(
        "{} layers, {} points, {} bytes of G-code drawn in {} bytes",
        d.layers.len(),
        d.points(),
        gcode.len(),
        bytes.len()
    );
}
