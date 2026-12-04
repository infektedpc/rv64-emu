//! `rv64-emu` — command-line runner for the rv64-emu RISC-V emulator.
//!
//! Usage:
//!
//! ```text
//! rv64-emu [--max-instructions N] [--trace] [--dump-regs]
//!          [--env KEY=VAL ...] [--] <program> [args...]
//! ```
//!
//! Loads a static riscv64 ELF and runs it in user mode. The
//! process exit code is the guest's exit code; a guest trap,
//! `EBREAK`, or an exhausted step budget exits non-zero with a
//! message on stderr.

use std::process::ExitCode;

use rv_linux_user::{RunOptions, RunOutcome, UserEmulator};

const USAGE: &str = "rv64-emu — RISC-V (RV64) emulator for Linux

usage: rv64-emu [options] <program> [args...]

options:
  --max-instructions N   stop after N instructions (default 10000000)
  --trace                log pc + decoded instruction to stderr
  --dump-regs            dump registers to stderr on halt/trap
  --env KEY=VAL          set a guest environment variable (repeatable)
  --                     end of options
  -h, --help             show this help

The guest's exit code becomes this process's exit code. A guest
trap, EBREAK, or exhausted step budget exits non-zero.";

struct Args {
    program: String,
    guest_args: Vec<String>,
    env: Vec<String>,
    max_instructions: u64,
    trace: bool,
    dump_regs: bool,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut args = Args {
        program: String::new(),
        guest_args: Vec::new(),
        env: Vec::new(),
        max_instructions: 10_000_000,
        trace: false,
        dump_regs: false,
    };
    let mut i = 0;
    let mut seen_dashdash = false;
    while i < argv.len() {
        let a = &argv[i];
        if !seen_dashdash && a == "--" {
            seen_dashdash = true;
            i += 1;
            continue;
        }
        if args.program.is_empty() && !seen_dashdash && a.starts_with("--") {
            match a.as_str() {
                "--trace" => args.trace = true,
                "--dump-regs" => args.dump_regs = true,
                "--help" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                "--max-instructions" => {
                    i += 1;
                    let n = argv.get(i).ok_or("--max-instructions needs a number")?;
                    args.max_instructions = n
                        .parse::<u64>()
                        .map_err(|_| format!("--max-instructions: '{n}' is not a number"))?;
                }
                "--env" => {
                    i += 1;
                    let kv = argv.get(i).ok_or("--env needs KEY=VAL")?;
                    if !kv.contains('=') {
                        return Err(format!("--env: '{kv}' is not KEY=VAL"));
                    }
                    args.env.push(kv.clone());
                }
                other => return Err(format!("unknown option: {other}")),
            }
            i += 1;
            continue;
        }
        if args.program.is_empty() && !seen_dashdash && a == "-h" {
            println!("{USAGE}");
            std::process::exit(0);
        }
        if args.program.is_empty() {
            args.program = a.clone();
        } else {
            args.guest_args.push(a.clone());
        }
        i += 1;
    }
    if args.program.is_empty() {
        return Err("no program given".to_string());
    }
    Ok(args)
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("rv64-emu: {e}");
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    let bytes = match std::fs::read(&args.program) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("rv64-emu: cannot read {}: {e}", args.program);
            return ExitCode::from(1);
        }
    };

    let mut emu = UserEmulator::new();
    let mut guest_argv = vec![args.program.clone()];
    guest_argv.extend(args.guest_args);
    if let Err(e) = emu.load_elf(&bytes, &guest_argv, &args.env) {
        eprintln!("rv64-emu: cannot load {}: {e}", args.program);
        return ExitCode::from(1);
    }

    let opts = RunOptions {
        max_steps: args.max_instructions,
        trace: args.trace,
    };
    let result = emu.run(opts);
    match result.outcome {
        RunOutcome::Exited(code) => {
            if args.dump_regs {
                emu.dump_regs();
            }
            ExitCode::from(code as u8)
        }
        RunOutcome::Trapped(trap) => {
            eprintln!(
                "rv64-emu: guest trapped: {:?} (tval {:#x}) at pc {:#x} after {} steps",
                trap.kind, trap.tval, emu.cpu.pc, result.steps
            );
            if args.dump_regs {
                emu.dump_regs();
            }
            ExitCode::from(1)
        }
        RunOutcome::Ebreak => {
            eprintln!(
                "rv64-emu: guest hit EBREAK at pc {:#x} after {} steps",
                emu.cpu.pc, result.steps
            );
            if args.dump_regs {
                emu.dump_regs();
            }
            ExitCode::from(1)
        }
        RunOutcome::MaxSteps => {
            eprintln!(
                "rv64-emu: step budget exhausted ({} instructions) at pc {:#x}",
                result.steps, emu.cpu.pc
            );
            if args.dump_regs {
                emu.dump_regs();
            }
            ExitCode::from(124)
        }
    }
}
