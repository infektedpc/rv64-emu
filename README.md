# rv64-emu

A fresh Rust RISC-V emulator for Linux, built in small rounds.

**Approach:** user-mode first (run riscv64 Linux binaries via a
syscall bridge, no kernel/MMU at first), then full-system (Sv39,
traps, MMIO). The CPU core is seeded from the proven `rv64emu` core
(`riscv-emulator-android/crates/rv64emu/` — RV64IMAFDC + Sv39 +
devices + ELF + kernel boot already verified there), restructured
around a `MemoryBus` trait — not a from-scratch CPU rewrite. The
genuinely new work is the user-mode syscalls, the CLI runner, and a
differential harness vs QEMU.

## Layout

| Crate | What it is | Repo |
| --- | --- | --- |
| `rv-core/` | RV64 CPU core: decoder, CSR file, bus trait, CPU | `infektedpc/rv-core` |
| `rv-devices/` | Memory-mapped devices (UART, CLINT, PLIC, virtio-MMIO) | `infektedpc/rv-devices` |
| `rv-linux-user/` | ELF loader + Linux user-mode syscall bridge | `infektedpc/rv64-emu` |
| `rv-cli/` | Command-line runner (`rv64-emu` binary) | `infektedpc/rv64-emu` |

Each crate is self-contained (its own `Cargo.toml`, `src/`,
`README` where applicable) so it pushes cleanly as its own repo.
Everything is UTF-8 text only — no binaries, no generated files.

## Round status

See [ROUNDLOG.md](ROUNDLOG.md). Round 1 (skeleton + RV64I core)
and Round 2 (user-mode hello world: ELF loader, syscall bridge,
`rv64-emu` runner) are done. The GUI (`rv64-emu-gui`, libcosmic,
Wayland only, no X11) comes later.

## Build

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --workspace
cargo clippy --workspace
cargo fmt --check
```

No QEMU or riscv64 cross-gcc is needed (or present) in the sandbox;
verification is via the in-crate test suites.
