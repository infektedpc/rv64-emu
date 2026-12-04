# rv64-emu round log

One entry per round: what landed, test counts, known limits.

## Round 1 — Skeleton + RV64I core (2026-12-04)

**What landed**

- Workspace at `rv64-emu/` with four crates (resolver 2, edition 2021):
  `rv-core`, `rv-devices` (stub), `rv-linux-user` (stub), `rv-cli`
  (stub binary, prints usage).
- `rv-core` (the real work):
  - `src/decode.rs` — table-driven decoder: field extraction, all five
    sign-extended immediates (I/S/B/U/J), `Instruction` enum. Decoding
    and execution are separate steps. M/A/C/F/D and unknown encodings
    decode to `Instruction::Illegal`.
  - `src/cpu.rs` — `Cpu<B: MemoryBus>`: `regs`/`fregs` (x0 hardwired,
    f32 NaN-boxing per the proven core: canonical NaN `0x7fc00000`
    boxes to `0xffff_ffff_7fc00000`), `pc`, `privilege` (U/S/M),
    `reservation` (LR/SC, Round 3), `step()` returning `StepOutcome`
    (`Ran` / `Trapped` / `Ecall` / `Ebreak` / `Halted`), `run()`.
    Full RV64I execution: LUI, AUIPC, JAL, JALR (bit 0 cleared),
    all 6 branches, all 8 loads, all 4 stores, OP-IMM + OP-IMM-32,
    OP + OP-32, FENCE/FENCE.I (no-op), ECALL/EBREAK as events,
    Zicsr CSRRW/CSRRS/CSRRC + immediates.
  - `src/csr.rs` — `CsrFile` with the proven core's masking: `sstatus`
    / `sie` / `sip` as masked views, `fcsr` as packed `fflags`+`frm`,
    `satp` WARL (Bare/Sv39 only — the Sv57 trap from the kernel boot),
    `misa`/`mhartid`/etc. read-only, counters read live values.
    New vs the proven core: CSR privilege check (bits [9:8] of the
    address vs current mode → IllegalInstruction).
  - `src/mmu.rs` — `MemoryBus` trait (fault-returning, never panics),
    `Trap`/`TrapKind` with cause codes, `FlatMemory` (Vec-backed,
    page-granular R/W/X perms, unmapped = access fault, misaligned
    multi-byte = misaligned trap). `fetch_u32` is the Round 6 hook
    for the X-permission check + Sv39 translation.
- `rv-core/README.md`, workspace `README.md`, this log.

**Verification**

- `cargo test --workspace`: **48 passed, 0 failed** (decode 9,
  cpu 26, csr 7, mmu 6). All in `rv-core`; the three stub crates
  compile with 0 tests.
- `cargo clippy --workspace --all-targets`: **0 warnings, 0 errors**.
- `cargo fmt --check`: clean.
- `cargo run -p rv-cli`: prints usage, exits 0.

**Carried over from the proven core** (`riscv-emulator-android`,
which booted a real Debian kernel and had 17 CPU bugs fixed in the
process): LUI/AUIPC 20-bit sign-extension, shift-immediate `funct7`
validation (RV64 shamt is 6 bits), `satp` WARL, `sstatus`/`sie`/`sip`
masking, `fcsr` packing, `misa`/`mhartid` read-only, counter-CSR
read-only fault rule for CSRRW/CSRRWI, `medeleg`/`mideleg` register
slots (values set by the handoff code in a later round).

**Deliberate differences from the proven core**

- `FlatMemory` faults on misaligned multi-byte accesses; the proven
  core handled unaligned loads byte-wise. User-mode Linux binaries
  are normally aligned; revisit if a real binary trips it.
- Traps are *reported* (`StepOutcome::Trapped`, pc left at the
  faulting instruction), not taken — no `mtvec`/`stvec` redirection
  yet (Round 6).
- `TIME` reads the cycle count (no CLINT yet, Round 6).
- CSR privilege check added (the proven core did not have it).

**Known limits / deferred to later rounds**

- M (Round 3), A incl. LR/SC (Round 3), C (Round 3), F/D (Round 4)
  all decode to `Illegal` and trap.
- No RVC: fetch requires 4-byte-aligned pc
  (`InstructionAddressMisaligned` otherwise).
- MRET/SRET/WFI/SFENCE.VMA decode to `Illegal` (Round 6).
- No trap delegation handling, no Sv39 walk, no interrupts
  (Round 6).
- No ELF loader, no syscalls, no runner (Round 2).
- No devices (Round 6).
- FP state exists (regs + `fcsr` + NaN-boxing + FS-dirty marking)
  but no FP instructions execute yet (Round 5).

## Round 2 — User-mode hello world (2026-12-04)

**What landed**

- `rv-linux-user/src/elf.rs` — ELF64 LE RISC-V loader, adapted
  from the proven core's `elf.rs` (same hand-written parsing, plus
  file offsets on segments, `PT_INTERP` rejection, and the loader
  itself): validates the header (64-bit LE, e_machine 243,
  ET_EXEC/ET_DYN), loads `PT_LOAD` segments into `FlatMemory`
  with their `p_flags` permissions, zero-fills `.bss`
  (`p_memsz > p_filesz`), unmaps everything outside the segments
  (stray accesses fault), and returns `LoadInfo` (entry, segments,
  `AT_PHDR` address, `phentsize`/`phnum`, page-aligned initial brk).
- `rv-linux-user/src/stack.rs` — initial stack + auxv at the top
  of guest memory: argc/argv/envp pointers + strings, auxv
  (`AT_PHDR`, `AT_PHENT`, `AT_PHNUM`, `AT_PAGESZ=4096`,
  `AT_HWCAP=0`, `AT_CLKTCK=100`, `AT_RANDOM` → 16 bytes from
  `/dev/urandom` with a fixed-seed fallback, `AT_ENTRY`,
  `AT_NULL`), 16-byte-aligned `sp`, 8 MiB stack with an unmapped
  guard page above it. (Parity pad keeps `sp` 16-aligned for any
  argc/envp count.)
- `rv-linux-user/src/syscall.rs` — the Linux syscall bridge
  (`a7` = number, `a0`–`a5` = args, `a0` = return). Implemented:
  exit 93, exit_group 94, write 64, read 63, openat 56, close 57,
  fstat 80, newfstatat 79, lseek 62, mmap 222, mprotect 226,
  munmap 215, brk 214, uname 160, getrandom 278,
  clock_gettime 113, ioctl 29 (`TIOCGWINSZ` only), prlimit64 261.
  Guest errors return negative Linux errnos in `a0` (unknown
  syscall → `-ENOSYS`, bad pointer → `-EFAULT`); the emulator
  never crashes on a guest error. Guest buffers go through the
  `MemoryBus`. Guest fds 0/1/2 are host stdio; 3+ are host
  `File`s. `mmap` is anonymous + file-backed, allocated downward
  from below the stack, with `MAP_FIXED` / hint support and
  allocation tracking (partial `munmap` splits records). `brk`
  maps/unmaps heap pages as it grows/shrinks. `struct stat` is the
  riscv64 asm-generic 128-byte layout.
- `rv-linux-user/src/emu.rs` — `UserEmulator`: owns
  `Cpu<FlatMemory>` + bridge state, `load_elf(bytes, argv, envp)`
  (CPU to user mode at `e_entry`, `a0` = argc, `a1` = argv,
  `sp` set), `run(RunOptions)` (max steps, `--trace` logging)
  returning `Exited(code)` / `Trapped` / `Ebreak` / `MaxSteps`.
  Guest layout (256 MiB): segments low, heap up to `0x0800_0000`,
  mmap area down from `0x0F7F_F000`, 8 MiB stack to `0x0FFF_F000`.
- `rv-linux-user/src/testelf.rs` — hand-assembled test ELFs:
  minimal instruction encoders + a valid ELF64 builder + a
  hello-world program (`write` + `exit_group`). No riscv64 cross
  toolchain exists in the sandbox, so this stands in for a
  cross-compiled static musl binary.
- `rv-cli/src/main.rs` — real runner: `rv64-emu
  [--max-instructions N] [--trace] [--dump-regs] [--env KEY=VAL
  ...] [--] <program> [args...]`. Process exit code = guest exit
  code; traps / `EBREAK` exit 1, exhausted budget exits 124,
  usage/load errors exit 2/1 with a stderr message.

**Verification**

- `cargo test --workspace`: **77 passed, 0 failed** (rv-core 48
  unchanged, rv-linux-user 22 new, rv-cli 7 new integration
  tests). New coverage: ELF loader (two-segment load with right
  perms + zeroed `.bss`, `AT_PHDR` value, bad magic / wrong
  machine / truncated / dynamic-binary rejection, segment out of
  RAM), stack/auxv (sp alignment, argc/argv/envp readable from
  guest memory, `AT_PHDR`/`AT_ENTRY`/`AT_NULL` present), syscall
  bridge (file write/read round-trip + `fstat` size, brk grow/
  shrink/query, mmap/munmap/mprotect round-trip + file-backed
  mmap, uname/clock/getrandom/ioctl/prlimit64, unknown syscall →
  `-ENOSYS`, bad pointer → `-EFAULT`), emulator (hello exits 0 in
  9 steps, trap stops the run, spin loop hits `MaxSteps`).
- **Hello-world gate (direct runs of the built binary):**
  `rv64-emu hello0.elf` prints `hello from rv64-emu` + newline,
  exit 0 — stdout verified **byte-identical** to the expected 20
  bytes (`cmp` clean). `hello42.elf` exits 42 with the same
  stdout; `hello-err.elf` writes the message to stderr, stdout
  empty, exit 0. `--trace`, `--dump-regs`, `--max-instructions 3`
  (exit 124), and a bad ELF (exit 1, `file too short to be an
  ELF`) all behave as documented.
- `cargo clippy --workspace --all-targets`: **0 warnings,
  0 errors**.
- `cargo fmt --check`: clean.

**Known limits / deferred**

- Dynamic binaries unsupported: `PT_INTERP` is rejected at load
  (only static executables / static PIE).
- `mmap`: `MAP_SHARED` is treated as private (no shared-file
  semantics); no `MAP_FIXED_NOREPLACE`; `MAP_FIXED` is refused
  outside the mmap area (heap/segments/stack); no guard against a
  hint overlapping a loaded segment (hints are confined to the
  mmap area); file-backed mappings are a snapshot copy, not a
  live shared mapping.
- `openat`: guest-relative paths resolve against the host working
  directory (or a guest directory fd); no chroot/sandboxing —
  the guest can open any host path the process can.
- `read`/`write` on pipes/sockets have no special handling
  (plain host `read`/`write`); `stdin` reads block like the host.
- `ioctl`: only `TIOCGWINSZ` (24×80); everything else is
  `-ENOTTY`. `prlimit64`: only pid 0, stored limits only.
- `clock_gettime`: `CLOCK_REALTIME` / `CLOCK_MONOTONIC` /
  `CLOCK_MONOTONIC_RAW` only.
- **No real cross-compiled binary was run**: there is no riscv64
  cross-gcc or QEMU in the sandbox. All guest code is
  hand-assembled by `testelf.rs` (AUIPC/ADDI/ECALL only). A real
  static musl binary exercises far more (startup code, relocs,
  `set_tid_address`, `rt_sigaction`, ... ) and is untested.
- Syscall buffers are copied byte-by-byte through the bus (slow
  for large transfers); bulk fast paths are a later optimisation.
- `Cpu::run` is not used by the emulator loop (it stops at the
  first ECALL); the loop steps the CPU directly.
