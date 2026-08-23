//! Boot a machine headlessly and print the screen, as text and as pixels.
//!
//! ```text
//! cargo run --release -p trs80-core --example boot
//! ```

use trs80_core::keyboard::InputSource;
use trs80_core::{
    CellRect, Machine, MachineConfig, Roms, Stop, StopSet, TextEncoding, TypingTiming,
};

fn wait_for(m: &mut Machine, needle: &str) {
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: needle.into(),
    });
    m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(4000.0));
}

fn show(m: &Machine, title: &str) {
    println!("\n=== {title} ({:.0} ms emulated) ===", m.millis());
    println!("+{}+", "-".repeat(64));
    for line in m.text(CellRect::FULL, TextEncoding::Unicode, false).lines() {
        println!("|{line}|");
    }
    println!("+{}+", "-".repeat(64));
}

fn main() {
    let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();

    wait_for(&mut m, "MEM SIZE");
    show(&m, "cold start");

    let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
    m.run_to_cycle(until);
    wait_for(&mut m, "READY");
    show(&m, "after answering MEMORY SIZE");

    for line in [
        "10 FOR I=1 TO 8\n",
        "20 PRINT I;\"SQUARED IS\";I*I\n",
        "30 NEXT\n",
        "RUN\n",
    ] {
        let until = m.type_text(line, &TypingTiming::FAST, InputSource::Agent);
        m.run_to_cycle(until);
        m.run_until(
            &StopSet::new().with(Stop::Idle {
                quiet_cycles: trs80_core::CYCLES_PER_FRAME * 6,
            }),
            m.cycles() + Machine::ms_to_cycles(10_000.0),
        );
    }
    show(&m, "a BASIC program");

    // Block graphics, at the 128x48 resolution SET and POINT address.
    for line in [
        "CLS\n",
        "10 FOR X=0 TO 127\n",
        "20 SET(X,24+20*SIN(X/10))\n",
        "30 NEXT\n",
        "RUN\n",
    ] {
        let until = m.type_text(line, &TypingTiming::FAST, InputSource::Agent);
        m.run_to_cycle(until);
        m.run_until(
            &StopSet::new().with(Stop::Idle {
                quiet_cycles: trs80_core::CYCLES_PER_FRAME * 6,
            }),
            m.cycles() + Machine::ms_to_cycles(30_000.0),
        );
    }
    show(&m, "block graphics as sextants");

    let blocks =
        m.hw.video
            .render_blocks(CellRect::new(0, 0, 64, 12).unwrap());
    println!("\n=== the same, at the native 128x48 graphics resolution ===");
    print!("{}", blocks.to_ascii('#', '.'));

    let gen = trs80_core::CharGen::new(&Roms::embedded()).unwrap();
    let px = m.hw.video.render(&gen, CellRect::new(0, 0, 16, 2).unwrap());
    println!(
        "\n=== top-left 16x2 cells at full 6x12 dot resolution ({}x{}) ===",
        px.w, px.h
    );
    print!("{}", px.to_ascii('#', ' '));
}
