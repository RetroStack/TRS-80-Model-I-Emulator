//! `trs80 presets`: the character generators and machines this build knows, and the modifications
//! that are flags rather than machines.

use super::*;

/// What `trs80 presets` prints: the character generators, the machines, then the modifications.
pub(crate) fn presets() -> Result<()> {
    println!("Character generators (--charset-set):");
    for c in CharSet::ALL {
        println!("  {:<3} {}", c.number(), c.describe());
    }
    println!("\nMachines (--preset):");
    for name in MachineConfig::PRESETS {
        let cfg = MachineConfig::preset(name).unwrap();
        println!("  {name:<18} {}", cfg.describe());
    }
    // A preset is a machine. Everything that was fitted to a machine rather
    // than built into one is a flag, and the flags are not discoverable from a
    // list of machine names — which is why `ei-48k-lowercase` existed at all.
    println!("\n{}", modifications());
    Ok(())
}

/// What `presets` says after the machines: the modifications, which are flags. The mod is
/// described as every front end describes it, from the core, and wrapped under its flag.
pub(crate) fn modifications() -> String {
    let words = format!(
        "the lowercase modification: {}. `--dos` turns it on by itself for a system that \
         assumes it.",
        trs80_core::config::LOWERCASE_MOD_IS
    );
    let (mut lines, mut line) = (Vec::new(), String::new());
    for word in words.split_whitespace() {
        if !line.is_empty() && line.len() + 1 + word.len() > 62 {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    lines.push(line);
    format!(
        "Modifications fit any of them, and are flags rather than presets:\n  --lowercase   {}",
        lines.join("\n                ")
    )
}
