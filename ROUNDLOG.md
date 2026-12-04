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

## Round 4a — F extension (2026-12-04)

**What landed** (all in `rv-core`, plus one stale-trap test updated
in `rv-linux-user`)

- `rv-core/src/decode.rs`: new `Instruction::FloatLoad` (FLW,
  opcode 0x07 funct3 2), `FloatStore` (FSW, 0x27 funct3 2),
  `Fma` (0x43/0x47/0x4b/0x4f, fmt=0 only, rm validated: 5/6
  reserved → `Illegal`), `FloatOp` (0x53, even funct7 only).
  Decoder validates the rest: FSQRT rs2==0, FSGNJ funct3 ≤ 2,
  FMIN/FMAX ≤ 1, FCMP ≤ 2, FCVT rs2 ≤ 3, FMV.X.W/FCLASS rs2 ≤ 1,
  FMV.W.X rs2==0. FLD/FSD, FMA.D (fmt=1), odd-funct7 FP-OP and
  FCVT.S.D (0x22/0x23) stay `Illegal` for the D round.
- `rv-core/src/cpu.rs`: `execute_fma` + `execute_fp_op` —
  FLW/FSW, FMADD.S/FMSUB.S/FNMSUB.S/FNMADD.S (single-rounding via
  `f32::mul_add`), FADD/SUB/MUL/DIV/SQRT.S, FSGNJ(N/X).S,
  FMIN/FMAX.S, FCVT.W/WU/L/LU.S, FEQ/FLT/FLE.S, FCLASS.S,
  FCVT.S.W/WU/L/LU, FMV.W.X/FMV.X.W. NaN-boxing via the existing
  `set_f32`; `misa` now reports F (bit 5). Stale tests updated:
  `illegal_instruction_traps` and `trap_stops_the_run` now use FLD,
  `misa_reports_mac` expects F set / D clear.
- Rounding: RNE is real (Rust f32/f64 ops are RNE); rm=1 (RTZ)
  truncates on conversions, rm=7 (DYN) reads `frm` from fcsr, other
  modes are accepted and treated as RNE.
- fflags: NV/DZ/OF/UF/NX actually accumulated into `fcsr.fflags`
  (the proven core's `set_fflags` was dead code). Exactness for NX
  uses exact f64 pairs (Knuth TwoSum) for add/sub/FMA, exact
  products for mul — a plain f64 intermediate can itself round
  across an f32 midpoint and set NX spuriously (the FMA test pins
  such a case). Signaling NaNs canonicalize to quiet (0x7fc00000)
  with NV; quiet-NaN results canonicalize too; FSGNJ preserves NaN
  payloads (bit op, no flags). Comparisons with NaN are false
  (sNaN also sets NV). FMIN/FMAX return the non-NaN operand,
  canonical NaN if both NaN, with the spec's signed-zero rules
  (FMIN(-0,+0)=-0, FMAX(-0,+0)=+0).

**Verification**

- `cargo test --workspace`: **113 passed, 0 failed** (rv-core 84,
  rv-linux-user 22, rv-cli 7) — up from 102. New: 10 F execution
  tests + 1 F decode test. New coverage: arithmetic incl. -0,
  infinities, NaN, sNaN/qNaN; FMA single-rounding (a=1.6875,
  b=0x3fdd1c50, c=-2^-100 → 0x403a8fe3, where double-rounding gives
  0x403a8fe4; FMSUB/FNMSUB/FNMADD bit patterns also pinned);
  conversions incl. RNE ties (2.5→2, 3.5→4), RTZ, overflow/NaN →
  max int + NV, int→float NX; comparisons + all ten FCLASS.S
  classes; sign-injection (incl. NaN-payload preservation), min/max
  NaN + signed-zero; fflags accumulation (DZ|OF|NX = 0x0d) and
  frm/DYN (RTZ via frm=1); NaN-boxing round-trip
  (FMV.W.X → FADD.S → FMV.X.W); FLW/FSW round-trip + misaligned
  traps; D forms still trap.
- `cargo test -p rv-cli`: **7 passed** — hello gate intact.
- `cargo clippy --workspace --all-targets`: **0 warnings, 0 errors**.
- `cargo fmt --check`: clean.

**Deliberate differences from the proven core**

- **FMA opcode mapping fixed.** The proven core negated the wrong
  operand for FMSUB/FNMSUB and treated FNMSUB/FNMADD (0x4b/0x4f)
  as double (its `is_double` tested the opcode, not fmt bits
  [26:25]). Here 0x43=a*b+c, 0x47=a*b-c, 0x4b=-(a*b)+c,
  0x4f=-(a*b)-c, fmt=0 only.
- **Conversions are rm-aware.** The proven core ignored rm (its
  float-to-int conversions always truncated, RTZ). Here RNE
  (`round_ties_even`) is the default, RTZ truncates.
- **fflags are accumulated** (see above); the proven core never set
  them. **MULH-style note:** like Round 3's MULH fix, porting
  surfaced real bugs in the source; the fixes are pinned by tests.

**Compressed FLW/FSW — NOT implemented, deliberately.** There are
no C.FLW/C.FSW encodings in RV64: they are RV32-only. In RV64 the
quadrant-0 funct3 1/5 slots (and quadrant-2 funct3 1/5) are
C.FLD/C.FSD/C.FLDSP/C.FSDSP — D-extension forms, which stay `None`
until the D round. Decoding them as FLW/FSW would mis-execute real
RV64 binaries. No compressed-F test exists for this reason; the
existing `compressed_illegal_traps_with_halfword_tval` test still
pins c.fld (0x2000) as trapping.

**Known limits / deferred to later rounds**

- D (Round 4b): FLD/FSD, FMA.D, all odd-funct7 FP-OP, FCVT.S.D/D.S,
  and the C.FLD/C.FSD/C.FLDSP/C.FSDSP expansions still trap / are
  `None`. `misa` bit 3 (D) still clear.
- Rounding is RNE-only in effect: RDN/RUP/RMM are accepted and
  treated as RNE; only RTZ (directly or via frm/DYN) changes
  behaviour, and only on conversions. FMA/arithmetic ignore rm
  beyond acceptance.
- FDIV/FSQRT NX uses the correctly-rounded f64 quotient/root, not
  an exact value: a pathological double-rounding case could mis-set
  NX there (add/sub/mul/FMA are exact via TwoSum/product).
- FCVT.S.LU for u64 > 2^53 goes through f64, so NX can be missed
  on huge unsigned inputs.
- **riscv-tests (RV64UF) NOT available offline** (same limit as
  Round 3): no `rv64u*` binaries, no cross-gcc, no QEMU.
  Coverage relies on the targeted tests above.

## Round 4b — D extension (2026-12-04)

**What landed** (all in `rv-core`, plus one stale-trap test updated
in `rv-linux-user`)

- `rv-core/src/decode.rs`: `FloatLoad` / `FloatStore` take funct3 3
  (FLD/FSD) with a new `is_double` flag; `Fma` accepts fmt=1 with
  `is_double` (fmt 2/3 still reserved); FP-OP accepts the odd
  `funct7` values (0x01/0x05/0x09/0x0d/0x11/0x15/0x21/0x2d/0x51/
  0x61/0x71) plus FCVT.S.D (0x22, rs2 must be 1) and FCVT.D.S (0x23,
  rs2 must be 0). funct7 0x79 (FMV.D.X) does not exist and stays
  `Illegal` — the proven core implemented it; it is deliberately NOT
  ported. Compressed: C.FLD/C.FSD (quadrant 0) and C.FLDSP/C.FSDSP
  (quadrant 2) now expand to FLD/FSD, ported from the proven core's
  layouts (incl. the c.fldsp immediate-field note); c.fldsp with
  rd=x0 is `None` (reserved, matching c.lwsp/c.ldsp).
- `rv-core/src/cpu.rs`: `execute_fma` takes `is_double` (D path:
  `f64::mul_add`, same corrected negation as 4a — 0x47 negates c,
  0x4b negates a, 0x4f negates both); new `execute_fp_op_d` —
  FADD/SUB/MUL/DIV/SQRT.D, FSGNJ(N/X).D (bit ops, NaN payloads
  preserved), FMIN/FMAX.D (non-NaN operand wins, signed-zero rules),
  FCVT.W/WU/L/LU.D, FCVT.S.D/FCVT.D.S, FCVT.D.W/WU/L/LU,
  FEQ/FLT/FLE.D, FCLASS.D, FMV.X.D (full 64 bits, no sign extension).
  f64 stored raw in `fregs` (no NaN-boxing for doubles); `misa` now
  reports D (bit 3). Stale tests updated: `illegal_instruction_traps`
  and `trap_stops_the_run` now use FMV.D.X, `misa_reports_mac`
  expects D set, `compressed_illegal_traps_with_halfword_tval` uses
  c.fldsp rd=x0.
- Rounding/fflags: same conventions as 4a — RNE real, other modes
  accepted-as-RNE, RTZ on conversions (incl. FCVT.S.D and int→D,
  where RTZ steps one ulp toward zero), fflags NV/DZ/OF/UF/NX
  accumulated, sNaN→canonical NaN + NV, comparisons with NaN false.
- Exactness for NX is exact in f64, not via f64 intermediates: FADD/
  FSUB use TwoSum, FMA.D uses TwoProd+TwoSum, and FMUL/FDIV/FSQRT
  use exact integer-mantissa comparison (`exact_mul_eq`: the 106-bit
  mantissa product is exact). Porting surfaced a real gap in the
  first attempt: Dekker TwoProd's intermediates round for subnormal
  operands, so 2^-1074 * 0.5 missed UF+NX until the integer check
  replaced it.

**Verification**

- `cargo test --workspace`: **123 passed, 0 failed** (rv-core 94,
  rv-linux-user 22, rv-cli 7) — up from 113. New: 10 D execution
  tests + D decode coverage in `decode.rs`. New coverage:
  arithmetic incl. -0, infinities, NaN, sNaN/qNaN; FMA.D
  single-rounding (a=1.6875, b=1+2^-49, c=-2^-52 → 0x3ffb00000000000c,
  where double-rounding gives ...000d; FMSUB/FNMSUB/FNMADD bit
  patterns also pinned, values checked against exact Fraction
  arithmetic); conversions D↔S (incl. 1e300 → +inf + OF|NX, RTZ
  truncation) and D↔int (incl. RNE ties, RTZ, overflow/NaN → max
  int + NV, int→D NX incl. 2^53+3 RNE→2^53+4 / RTZ→2^53+2 and
  u64::MAX RNE→2^64 / RTZ→2^64-2^11); comparisons + all ten
  FCLASS.D classes; sign-injection (incl. NaN-payload preservation),
  min/max NaN + signed-zero; fflags accumulation (DZ|OF|NX = 0x0d)
  and frm/DYN (RTZ via frm=1); FMV.X.D bit-exactness (incl. no
  sign-extension); FLD/FSD round-trip + misaligned traps;
  compressed FLD/FSD/FLDSP/FSDSP execution with 2-byte fall-through.
- `cargo test -p rv-cli`: **7 passed** — hello gate intact.
- `cargo clippy --workspace --all-targets`: **0 warnings, 0 errors**
  (one structural fix along the way: `execute_fma` takes its three
  source registers as `[usize; 3]` to stay under the argument-count
  lint).
- `cargo fmt --check`: clean.

**Deliberate differences from the proven core**

- **FMA.D opcode mapping fixed** (same bug class as 4a): the proven
  core negated the wrong operand for FMSUB/FNMSUB and read fmt off
  the opcode (0x4b/0x4f), so FNMSUB/FNMADD were always "double"
  and FMSUB was wrong. Here fmt comes from the decoder and the
  negation follows the opcode (0x47→c, 0x4b→a, 0x4f→both).
- **Conversions are rm-aware** (same fix as 4a): the proven core
  always truncated float-to-int and ignored rm on int-to-float.
- **FSGNJ.D is a bit op** (the proven core used float arithmetic,
  which mangles NaN payloads and -0 handling).
- **FMIN/FMAX.D use the spec's rules** (non-NaN operand wins,
  signed-zero rules) instead of Rust's `min`/`max`.
- **fflags are accumulated** (the proven core never set them), and
  **FMV.D.X is not implemented** (it does not exist).
- **NX is exact for D** via integer mantissas (see above); the
  proven core set no fflags at all.

## Round 4 — complete (F + D, 2026-12-04)

Round 4a (F) + Round 4b (D) together: full single- and
double-precision FP execution in `rv-core` — FLW/FLD, FSW/FSD,
FMA.S/D (single-rounding, corrected opcode mapping), all FP-OP
arithmetic / sign-injection / min-max / converts (S↔D, float↔int,
rm-aware RNE/RTZ) / compares / FCLASS / FMV, plus compressed
C.FLD/C.FSD/C.FLDSP/C.FSDSP, live fflags, and `misa` F+D bits set.
Test counts: **123 passed, 0 failed** (rv-core 94, rv-linux-user 22,
rv-cli 7), up from 102 at the end of Round 3 (113 after 4a, 123
after 4b). Clippy 0 warnings, fmt clean, hello gate intact.

**Known limits (whole of Round 4)**

- Rounding is RNE-only in effect: RDN/RUP/RMM are accepted and
  treated as RNE; only RTZ (directly or via frm/DYN) changes
  behaviour, and only on conversions. FMA/arithmetic ignore rm
  beyond acceptance.
- FADD/FSUB/FMA NX uses exact TwoSum/TwoProd pairs; FMUL/FDIV/
  FSQRT NX uses exact integer-mantissa comparison. The F-side
  FDIV/FSQRT NX caveat from 4a stands (correctly-rounded f64
  quotient/root, not exact) — the D side does not share it.
- FCVT.S.LU for u64 > 2^53 goes through f64, so NX can be missed
  on huge unsigned inputs (4a note, unchanged).
- FMA.D exactness (TwoProd + TwoSum) degrades for subnormal or
  overflowing intermediates, the same way the F side's does; no test
  pins such a case.
- **riscv-tests (RV64UF/RV64UD) NOT available offline** (same limit
  as Round 3): no `rv64u*` binaries, no cross-gcc, no QEMU.
  Coverage relies on the targeted tests above.

## Round 3 — M, A, C (2026-12-04)

**What landed** (all in `rv-core`, plus a trace-path update in
`rv-linux-user`)

- `rv-core/src/decode.rs`:
  - M: opcode 0x33/0x3b with `funct7` 0x01 now decode to `Op` /
    `OpW` (all eight funct3 values for 64-bit; 0/4/5/6/7 for W).
  - A: new `Instruction::Amo { funct3, funct5, aq, rl, rd, rs1,
    rs2 }` for opcode 0x2f; funct3 2 (W) / 3 (D) only, funct5 in
    {0,1,2,3,4,8,12,16,20,24,28}; aq/rl bits accepted.
  - C: new `expand_compressed(u16) -> Option<u32>`, ported from
    the proven core's `expand_compressed` with its fixed bugs
    carried over (c.addi4spn rd′ = bits[4:2], c.ldsp/c.lwsp
    immediate fields, CA-format selector bit 12, c.srli funct3 5,
    c.lui 6-bit sign extension, compressed control flow via the
    expanded instruction's next-pc). F/D compressed forms
    (c.fld/c.fsd/c.fldsp/c.fsdsp) expand to `None` until Round 4.
    Two stricter-than-proven-core reserved checks added:
    c.lwsp/c.ldsp with rd=x0 and c.jr with rs1=x0 are `None`
    (reserved per the C spec). C.SRLI/C.SRAI/C.SLLI with shamt=0
    are HINTs, not reserved — they expand to a no-op shift, as
    the proven core did (verified against the ratified C spec).
- `rv-core/src/cpu.rs`:
  - Fetch is in 16-bit halves (`fetch_u16`, new `MemoryBus`
    hook alongside `fetch_u32`): IALIGN=16, any 2-byte-aligned
    pc is a valid fetch address, 32-bit instructions may start
    on a 2-byte boundary, odd pcs still fault as
    `InstructionAddressMisaligned`. Compressed instructions
    expand and execute with a 2-byte fall-through (link values
    and branch targets are pc+2-relative); a reserved expansion
    traps as `IllegalInstruction` with the halfword as `tval`.
  - M execution in `Op`/`OpW`: MUL, MULH, MULHSU, MULHU, DIV,
    DIVU, REM, REMU + W variants, via 128-bit products and the
    spec edge cases: /0 → quotient all 1s (-1 / 0), remainder =
    dividend; INT64_MIN / -1 → INT64_MIN, remainder 0 (and the
    i32 equivalents for the W forms).
  - A execution in new `execute_amo`, through the `MemoryBus`
    (permission/alignment faults surface as traps; misaligned
    AMO/LR/SC fault as Store/AMO address misaligned, cause 6):
    all 10 AMO ops × W/D, LR sets `Cpu::reservation`, SC
    succeeds only while the reservation still names that
    address (0 on success, 1 on failure) and always clears it.
    Any store to the reserved address (plain store, AMO store)
    clears it, as does any exception (cleared in `step()` on
    every non-`Ran` outcome).
  - `misa` now reports A (bit 0), C (bit 2), M (bit 12) alongside
    I/S/U; F/D bits wait for Round 4.
- `rv-core/src/mmu.rs`: `MemoryBus::fetch_u16` added (default =
  plain read; Round 6 overrides it with `fetch_u32`).
- `rv-core/src/lib.rs`: `expand_compressed` re-exported.
- `rv-linux-user/src/emu.rs`: `--trace` now fetches in halves
  and prints the expanded form for compressed instructions
  (a 2-byte-aligned pc used to print `<unmapped>`).
- Tests updated for the new semantics: Round 1's
  `illegal_instruction_traps` (mul) and `misaligned_pc_traps`
  (pc 0x1002) and Round 2's `trap_stops_the_run` (MUL ELF) now
  use still-illegal examples (FLW / odd pc).

**Verification**

- `cargo test --workspace`: **102 passed, 0 failed** (rv-core
  73, rv-linux-user 22, rv-cli 7) — up from 77. New: M (3
  tests: mul/mulh/mulhsu/mulhu incl. the distinguishing
  INT64_MIN × -1 case, div/rem edge cases, W variants),
  A (7: all 10 AMO ops in D, W forms with sign-extension,
  aq/rl accepted, LR/SC success/failure/wrong-address/
  intervening-store, W variants, misaligned traps, unmapped
  LR trap), C (decode 2: expansion spot checks incl. the
  proven-core bug cases 0x0080/0x66a2/0x800d/0x8c05 and
  reserved encodings; execute 11: pc+2 advancement,
  addi4spn writing x8 not x9, load/store round-trips incl.
  c.ldsp/c.lwsp immediates, immediate/shift/CA arithmetic,
  addi16sp + lui sign extension, mv/add, c.j/beqz/bnez,
  c.jr/c.jalr with pc+2 link, c.ebreak, illegal halfword
  tval, mixed 16/32-bit fetch at a 2-byte boundary, misa
  bits).
- `cargo test -p rv-cli`: **7 passed** — hello gate intact.
- `cargo clippy --workspace --all-targets`: **0 warnings,
  0 errors** (two ported `as u32` casts removed).
- `cargo fmt --check`: clean.
- **riscv-tests (RV64UM/RV64UA/RV64UC): NOT available
  offline.** No `rv64u*` binaries, no riscv-tests tree, and
  nothing in the cargo registry in the sandbox; there is also
  no riscv64 cross-gcc or QEMU to build or run them with.
  Coverage relies on the targeted tests above. A real
  cross-compiled static binary remains untested (same limit
  as Round 2).

**Deliberate differences from the proven core**

- **MULH/MULHSU are architecturally correct here.** The proven
  core computed both as `(a as i128).wrapping_mul(b as i128)`
  — `u64 as i128` zero-extends, so both were MULHU semantics.
  Here MULH is signed×signed, MULHSU is signed rs1 × unsigned
  rs2, MULHU is unsigned×unsigned (128-bit products, high 64).
  The `mul_and_mulh_variants` test pins the difference:
  INT64_MIN × -1 gives MULH high 0, MULHSU high
  0x8000_0000_0000_0000, MULHU high 0x7fff_ffff_ffff_ffff.
- aq/rl bits are accepted and ignored (ordering is a no-op on
  this single-hart in-order emulator).
- LR/SC reservation granularity is exact-address: only a store
  to the exact reserved address clears it (not an overlapping
  store of a different size).
- The two extra reserved-encoding checks above (c.lwsp/c.ldsp
  rd=x0, c.jr rs1=x0) go beyond the proven core, which expanded
  them.

**Known limits / deferred to later rounds**

- F/D (Round 4): FLW/FSW and c.fld/c.fsd/c.fldsp/c.fsdsp still
  decode to `Illegal` / expand to `None`.
- No fence-acquire/release semantics beyond accepting aq/rl;
  no multi-hart (single hart only, so no real contention).
- `FlatMemory` still faults on misaligned multi-byte accesses
  (Round 1 difference, unchanged).
- Compressed fetch reads two halves through the bus; a 32-bit
  instruction straddling a page boundary faults on the second
  half as `InstructionAccessFault`.

## Round 5 — Differential harness & hardening (2026-12-04)

**What landed**

- `rv-cli` differential mode (`rv-cli/src/main.rs`): `--expect-stdout
  <file> --expect-stderr <file> --expect-exit <code>` runs the guest,
  captures its output, and compares. Match exits 0 silently; mismatch
  prints a diff (first differing byte, line number, expected vs actual
  line text) to stderr and exits 3. A guest that traps, hits EBREAK,
  or exhausts its step budget never satisfies an expectation. Missing
  expectation files and out-of-range exit codes are usage errors
  (exit 2). Documented in `rv-cli` usage, the workspace README (which
  also drops the stale "differential harness vs QEMU" wording), and
  `rv-cli/tests/differential.rs` (7 tests).
- Test-program corpus (`rv-linux-user/src/testelf.rs` encoders +
  `GuestProgram` builder, `rv-linux-user/tests/corpus.rs`, 12 tests):
  hand-assembled guest programs per extension/edge case, each with
  recorded expected stdout/exit or trap kind, driven in-process:
  - M: div-by-zero, INT64_MIN/-1, MULH vs MULHSU vs MULHU.
  - A: AMO ops (incl. W-form), LR/SC success + failure (wrong
    address, overlapping store).
  - C: compressed branches/jumps, c.addi4spn, sp-relative loads.
  - F/D: FMA single-rounding cases, conversions with overflow,
    FCLASS (all ten classes), NaN-boxing round-trip.
  - CSR: illegal CSR from U-mode, read-only CSR write fault,
    satp WARL (Sv57 rejected, Sv39 accepted, fcsr readback).
  - Decoder: illegal encodings trap, reserved compressed encoding,
    JALR clearing bit 0, x0 hardwired under every write path
    (lui/addi/add/lw/AMO/csrrw/jal/jalr).
- Fuzz/invariant runs (`rv-linux-user/tests/fuzz.rs`, 1 test, 64
  seeds): deterministic xorshift64 generator emitting random valid
  RV64 sequences (R/OP-IMM/loads/stores/branches/JAL/JALR/AMO/FP/
  compressed via `expand_compressed`), run bounded (8192 steps),
  asserting after each run: no panic, x0 == 0, pc 2-byte aligned,
  fcsr fflags only gains bits (prologue sets all of them; no CSR
  instructions are generated), data page still readable. 64 seeds:
  57 trapped, 7 max-steps. A one-off 2000-seed sweep also passed
  (1893 trapped, 107 max-steps) with no invariant violations.
- Syscall hardening (`rv-linux-user/src/syscall.rs`,
  `syscall_edge_cases_round5`): write/read count 0 (valid fd -> 0,
  bad/wrong-direction fd -> -EBADF), brk below heap start refused,
  mmap/munmap length 0 -> -EINVAL, munmap of unmapped range -> 0,
  munmap out-of-range/unaligned -> -EINVAL, openat nonexistent ->
  -ENOENT, read from a directory fd -> -EISDIR, open(O_RDWR) on a
  directory -> -EISDIR at open time, clock_gettime bad clockid ->
  -EINVAL and bad pointer -> -EFAULT, unknown syscall -> -ENOSYS.

**Bugs found and fixed (CPU/bridge — real)**

- **FCLASS decoder rejected genuine FCLASS.** The FP-OP arm
  required `funct3 == 0 && rs2 <= 1` for funct7 0x70/0x71, but real
  FCLASS.S/D has funct3=1, rs2=1 (FMV.X has funct3=0, rs2=0). The
  decoder accepted the reserved funct3=0/rs2=1 form and rejected
  real FCLASS. Fixed in `rv-core/src/decode.rs` (validation now
  `(funct3 == 0 && rs2 == 0) || (funct3 == 1 && rs2 == 1)`); the
  Round 4 FCLASS tests had encoded the reserved form and were
  corrected to funct3=1. Found by the corpus F/D programs.
- **CSRRS/CSRRC to a read-only CSR did not fault.** `execute_csr`
  only faulted CSRRW to counter CSRs; CSRRS/CSRRC with a nonzero
  source, and CSRRW to other read-only CSRs (e.g. mhartid), slipped
  through. Fixed with the general rule: fault IllegalInstruction
  when the instruction writes and CSR address bits [11:10] == 0b11.
  New test `csr_read_only_write_faults_for_all_write_forms`.
- **read/write with count 0 returned 0 for any fd.** Linux returns
  -EBADF for a bad or wrong-direction fd even with count 0. Both
  syscalls now validate the fd before the count-0 shortcut.
- **`load_elf` wiped stdout/stderr capture.** It replaces the
  syscall state, so capture enabled before loading (what the CLI
  does in differential mode) was silently discarded and every
  comparison saw 0 bytes. `load_elf` now preserves the capture
  setting across the state reset (`SyscallState::capturing()`).

**Bugs found in the test harness itself (not the CPU)**

- `li64` sign-extended the low 32 bits, borrowing from the high
  part (u64::MAX assembled as 0xfffffffeffffffff). Fixed by
  zero-extending the low part before the final add.
- C program used `addi(sp, sp, 0x800)`, which does not fit a
  12-bit immediate and decoded as -2048. Fixed to lui + addi -2048.
- F/D programs used funct7 0xe0/0xf0/0xe1 for FMV ops; those exceed
  7 bits and truncated to different instructions. Correct: FMV.X.W
  0x70, FMV.W.X 0x78, FMV.X.D 0x71.
- A program: W-form AMO used the wrong cell address; and AMO.W
  writes only 32 bits, so the 64-bit cell reads
  0x0000_0000_ffff_ffff, not u64::MAX.
- Corpus F/D expectations used the raw 32-bit FMV.X.W result;
  FMV.X.W sign-extends, so fnmsub/fnmadd expect
  0xffff_ffff_c03a_8fe4 / 0xffff_ffff_c03a_8fe3.
- The write-to-a-directory-fd expectation was -EISDIR; Linux
  returns -EBADF because the fd is O_RDONLY (access mode is
  checked before file type). Test corrected, plus the O_RDWR
  open-time -EISDIR case.
- Misaligned-fetch guest program replaced: JALR clears bit 0 of
  its target, so guest code with C enabled cannot produce an odd
  pc; replaced with a JALR-clears-bit-0 program. Odd-pc fetch is
  already covered by the rv-core `misaligned_pc_traps` unit test
  (direct pc set).

**Test counts**

- Total **145** (was 123 at the start of the round): rv-core 95,
  rv-linux-user lib 23, corpus 12, fuzz 1, rv-cli hello 7,
  rv-cli differential 7. All green.
- `cargo clippy --workspace --all-targets`: zero errors, zero
  warnings (three Round 5 warnings cleaned: empty line after a
  doc comment in csr.rs, `* -1` in testelf.rs, unused import in
  differential.rs).
- `cargo fmt --check`: clean.

**Known limits / deferred**

- **No differential oracle.** No QEMU, no cross-gcc, no
  riscv-tests offline (same as Rounds 3–4). The harness compares
  against recorded expectations and invariants only; nothing in
  this round claims a QEMU comparison.
- **Sv39 deferred to Round 6** (page-table walk not yet
  implemented): misaligned superpages, permission bits, A/D
  updates all wait for the walk.
- RNE-only rounding unchanged; FlatMemory still faults on
  misaligned multi-byte accesses; no real cross-compiled binary
  run yet (same limits as Rounds 2–4).
- JALR clears bit 0, so an odd pc is unreachable from guest code
  with C enabled; a genuinely misaligned fetch is reachable only
  via trap return (Round 6) or a direct pc set.
- Fuzz invariants are the ones the task listed (x0, pc alignment,
  fflags monotonicity, bus integrity, bounded steps); it does not
  check outputs, and CSR instructions are excluded from the
  generated body so the fflags invariant stays meaningful.

## Round 6a — Trap machinery + Sv39 (2026-12-04)

**What landed** (all in `rv-core`, plus a minimal bridge adaptation
in `rv-linux-user`)

- `rv-core/src/decode.rs`: `Instruction::Mret` / `Sret` / `Wfi` /
  `SfenceVma { rs1, rs2 }` (SYSTEM funct3-0 encodings 0x302 /
  0x102 / 0x105; SFENCE.VMA matched on funct7 0x09, not the whole
  immediate — the proven core's fix #11: 0x7b2 is DRET, not
  SFENCE.VMA, and DRET stays `Illegal` here, no debugger).
- `rv-core/src/cpu.rs` — traps are now *taken*, not reported:
  `step()` takes every synchronous exception via `take_trap`
  (`*epc` = faulting pc, `*cause`, `*tval`, MPP/SPP saved,
  MPIE/SPIE saved + MIE/SIE cleared, privilege to M — or S if
  delegated — pc to `*tvec` direct for exceptions). ECALL
  (cause 8/9/11 by mode, `*tval` 0) and EBREAK (cause 3, `*tval`
  the faulting pc) are taken traps too, and still return their
  `StepOutcome::Ecall` / `Ebreak` so the bridge keeps its hook.
  `take_interrupt` (cause bit 63 set, `*epc` = next instruction,
  `*tval` 0, vectored `*tvec` = base + 4*cause when mode is 1).
  `check_interrupts` at instruction boundaries in spec priority
  (MEI > MSI > MTI > SEI > SSI > STI), `Cpu::set_interrupt_pending`
  (mask, bool) as the CLINT/PLIC hook for 6b, `wfi` flag +
  `StepOutcome::Waiting` / `RunOutcome::Waiting` (sleeps until an
  enabled pending interrupt; wakes even when the interrupt cannot
  be taken yet, then resumes). MRET/SRET restore privilege + pc +
  interrupt-enable bits (`Cpu::mret` / `sret` are public so the
  bridge can reuse them); `return_from_ecall` advances MEPC past
  the 4-byte ECALL then MRETs. `run()` stops on the first trap /
  interrupt / WFI sleep (full-system loops should call `step()`
  directly). New outcomes: `StepOutcome::Interrupt(u64)`,
  `StepOutcome::Waiting`, `RunOutcome::Interrupted(u64)`,
  `RunOutcome::Waiting`.
- `rv-core/src/csr.rs`: `CsrFile::apply_handoff_delegation()`
  sets medeleg=0xb109 / mideleg=0x222 (the OpenSBI-style values
  from the proven core, README fix #15). Applied by the
  machine-mode firmware handoff (6b's boot code) — NOT at reset:
  a reset CPU leaves both at 0 (all traps to M), which is what
  the user-mode emulator relies on (it has no S-mode handler).
- `rv-core/src/mmu.rs`: `Sv39Memory<B>` — a translating bus over
  any physical bus. 3-level walk (VPN[2]/[1]/[0]), Bare (mode 0)
  passthrough, pointer-PTE check `!v || (!r && w)` (proven-core
  fix #17: R=W=X=0, V=1 descends), 1 GiB / 2 MiB superpages with
  misaligned-superpage faults (low 18 / 9 PPN bits must be 0),
  permission rules (U-mode only U pages; S-mode no U pages
  without SUM — loads/stores only, S fetch from a U page always
  faults; X for fetch, W for store, MXR loads from X pages),
  A/D bits written back through the bus (never faults on a
  missing A), non-canonical VAs fault, PTE-read / physical faults
  become access faults with `tval` = the VA. The CPU pushes
  satp/privilege/SUM/MXR into the bus via the new
  `MemoryBus::set_vm_state` hook (default no-op) at the top of
  every step. `FlatMemory` itself is unchanged for user mode,
  except its fetch hooks now report instruction-fetch trap kinds
  (so an Sv39 fetch page fault survives instead of being
  re-labelled an access fault).
- `rv-linux-user/src/emu.rs`: after a taken ECALL-U the bridge
  calls `cpu.return_from_ecall()` (MEPC += 4, MRET back to U);
  the non-U ECALL arm now reports MEPC (pc is the handler now);
  `Interrupt` / `Waiting` are stepped through (unreachable in
  user mode — no device raises interrupts there).

**Deliberate differences from the proven core**

- **`*epc` is the faulting instruction's address for ECALL/EBREAK
  too** (the handler advances it before returning) — the spec
  rule, and what the proven core's `take_trap(t, pc)` does. The
  task brief said "pc+4 for ECALL/EBREAK per spec"; that would be
  the *resume* address, not the `*epc` value — flagging here so
  the coordinator can confirm. The bridge path
  (`return_from_ecall`) is what advances past the ECALL.
- **Interrupt take rule fixed.** The proven core required
  MIE/SIE in S/U mode too; the spec takes an interrupt whenever
  its target privilege is *above* the current one, and only gates
  on xIE when target == current. So: S-mode takes a non-delegated
  interrupt regardless of MIE, U-mode takes any enabled pending
  interrupt regardless of SIE/MIE.
- **SSIP via `sip` feeds interrupts.** The proven core's
  effective-MIP read raw MIP only, so an SSIP set through `sip`
  never fired. Here `effective_mip()` ORs in sip.SSIP.
- **Superpage misalignment faults + U/SUM/MXR checks added** —
  the proven core computed superpage addresses without checking
  the low PPN bits and checked none of the U/SUM/MXR rules.
- MPRV and mstatus.TSR/TW are not implemented (both read 0, so
  SRET is always legal in S-mode and WFI is legal in U-mode);
  MRET does not clear MPRV. DRET stays illegal (no debugger).

**Tests adapted (traps-are-reported → traps-are-taken)**

- `ecall_reports_privilege`, `ebreak_reports_event`,
  `illegal_instruction_traps`,
  `compressed_illegal_traps_with_halfword_tval`: the `pc ==
  faulting pc` assertions became `*epc` / `*cause` / `*tval` /
  `pc == handler` assertions.
- `compressed_ebreak_advances_by_two` renamed to
  `compressed_ebreak_taken_as_trap` (a c.ebreak no longer
  advances pc by two — it traps to the handler).

**Verification**

- `cargo test --workspace`: **172 passed, 0 failed** (rv-core
  121, rv-linux-user lib 23, corpus 12, fuzz 1, rv-cli hello 7,
  rv-cli differential 7) — up from 145. New: 1 decode test
  (MRET/SRET/WFI/SFENCE.VMA/DRET-illegal), 1 csr test
  (handoff values), 9 mmu tests (Bare passthrough, 3-level walk,
  2 MiB + 1 GiB superpages, misaligned-superpage faults,
  permission faults U/S/SUM/MXR/fetch, A/D write-back, invalid
  PTE forms, non-canonical VAs, VA tvals), 15 cpu tests (trap
  entry M/S, vectored tvec, MRET/SRET restore + privilege
  faults, delegation to S incl. ECALL-U and mideleg, interrupt
  priority 11>3>7>9>1>5, masking + take rules per privilege,
  SSIP-via-sip, WFI sleep + wake + wake-without-take, SFENCE.VMA
  no-op + U-mode fault, ECALL trap + bridge return, Sv39 fetch /
  load through translation, Sv39 page-fault trap entry,
  Sv39 fetch from a non-X page, Sv57 WARL through the CPU).
- `cargo test -p rv-cli`: **7 passed** — hello gate intact
  (byte-identical `hello from rv64-emu\n`, exit 0; the ECALL
  trap + `return_from_ecall` round-trip still takes 9 steps).
- `cargo clippy --workspace --all-targets`: **0 warnings,
  0 errors**.
- `cargo fmt --check`: clean.

**Known limits / deferred to 6b**

- Devices + boot are 6b: no CLINT/PLIC/UART yet, so
  `set_interrupt_pending` has no caller and `TIME` still reads
  the cycle count; no SBI handling (an S-mode ECALL with no
  firmware traps to M with mtvec=0, same as the proven core's
  pre-SBI behaviour).
- No TLB is cached, so SFENCE.VMA is a pure no-op (ASID/address
  operands accepted, ignored).
- `FlatMemory` still faults on misaligned multi-byte accesses;
  no real cross-compiled binary run yet (same limits as
  Rounds 2–5).

## Round 6b — Devices, system bus, SBI, boot (2026-12-04)

**What landed** (all in `rv-devices`, plus the `--system` / `--kernel`
modes in `rv-cli`; `rv-core` needed no changes — every hook 6a left
already existed)

- `rv-devices/src/uart.rs` — NS16550A UART, ported from the proven
  core's `memory.rs`: THR/RBR, IER, LCR (DLAB), MCR, LSR (THRE/TEMT
  always set, DR when input waits), SCR, divisor latch. Output to a
  `Vec` + an optional host-stdout sink (`echo_stdout`, enabled by
  the system runner so guest output reaches the terminal live).
- `rv-devices/src/clint.rs` — CLINT, ported: MSIP, MTIMECMP, MTIME
  at 10 MHz (1 tick per 10 cycles, accumulated).
- `rv-devices/src/plic.rs` — PLIC, ported: priorities, pending,
  enables, threshold, claim/complete for the M (0) and S (1)
  contexts. UART IRQ 10 wired; virtio IRQs unwired (guests poll).
- `rv-devices/src/fb.rs` — simple framebuffer, ported: 1024x768
  XRGB8888 default, regs at 0x4000_0000, pixels at 0x4001_0000.
- `rv-devices/src/virtio.rs` — virtio-MMIO transport + devices,
  ported from the proven core's `devices.rs`: split virtqueue
  helpers, legacy virtio-mmio v2 (magic/version/device id, feature
  and queue registers, notify), blk (read/write/flush, 512-byte
  sectors, in-memory image), gpu 2D (GET_DISPLAY_INFO,
  CREATE_2D, UNREF, SET_SCANOUT, FLUSH, TRANSFER_TO_HOST_2D,
  ATTACH/DETACH_BACKING; 3D returns ERR_UNSPEC), input (device 18,
  EV_KEY/EV_REL/EV_ABS/EV_SYN, BTN_TOUCH 330).
- `rv-devices/src/bus.rs` — `SystemBus`, the physical bus
  implementing `MemoryBus`: RAM at 0x8000_0000 (default 128 MiB,
  plain `Vec`, byte-wise multi-byte access like the proven core —
  the Sv39 layer above enforces alignment/permissions), UART /
  CLINT / PLIC / framebuffer / virtio routing, 32-bit MMIO register
  fast paths (PLIC claim, virtio notify → queue processing),
  64-bit CLINT fast path. Unmapped addresses fault with an access
  fault (load/store/fetch kind by access) — never read as 0.
- `rv-devices/src/dtb.rs` — the proven core's DTB builder, verbatim
  (FDT v17: root, chosen, memory, cpus, soc with uart/virtio/
  clint/plic).
- `rv-devices/src/sbi.rs` — SBI handler, ported from the proven
  core's `Cpu::handle_sbi`: legacy putchar/getchar, DBCN
  write/read/write-byte, TIME set_timer, BASE (spec 2.0, impl id,
  probe), HSM hart_get_status, IPI/RFNC no-op returning 0. Unknown
  EIDs/fids return -2, never trap. DBCN memory access goes through
  the CPU's bus (translates under Sv39). One real difference from
  the proven core: the caller mode is read from MPP, not the
  current privilege — the ECALL was already taken as a trap by the
  time the runner calls the handler, so the CPU is in M-mode.
  TIME set_timer also clears STIP (OpenSBI parity: the handled
  timer interrupt must not retake).
- `rv-devices/src/system.rs` — `SystemEmulator`: bare-metal ELF
  loader (PT_LOAD to physical addresses, BSS zeroed, M-mode entry,
  SP = top of RAM, no delegation) and `load_linux_kernel` (ELF
  vmlinux or flat Image magic `RSC\x05` at 0x38 loaded at
  0x80200000; initrd just below the DTB; DTB 1 MiB below top of
  RAM; a0 = hartid 0, a1 = DTB address; delegation applied via
  `apply_handoff_delegation`; S-mode entry). The run loop pumps
  the CLINT (1 cycle/step) + PLIC bits into `set_interrupt_pending`
  each step (MTIP/MSIP/MEIP from the machine sources, SEIP straight
  from the PLIC S context — a kernel enables S-context sources and
  there is no M firmware to set M-context enables; STIP is
  level-driven from the timer), delivers pending virtio-input
  events, intercepts ECALL-S/U as SBI calls (then
  `return_from_ecall`), halts on the EBREAK convention (a0 =
  0xdead, exit code in a1), advances time 10,000 cycles per WFI
  wait, and fails loudly (instead of spinning) when a trap or
  interrupt lands on address 0 (no handler installed). Machine
  timer/external/software interrupts taken with no M handler are
  forwarded to the S-level pending bit + MRET (minimal M-mode
  firmware for a kernel); MTIP is suppressed after a forward until
  the guest programs a new mtimecmp, or the M-trap would retake
  forever and STI would never run.
- `rv-cli`: `--system <elf>` (bare-metal boot) and
  `--kernel <image> [--initrd FILE] [--bootargs ARGS]` (Linux
  boot, default bootargs `console=ttyS0`). Mutually exclusive;
  differential mode (`--expect-*`) stays user-mode only (usage
  error). `--max-instructions` / `--trace` / `--dump-regs` apply.
  Exit codes: guest halt code, 124 on budget exhaustion, 1 on
  guest failure / load error, 2 on usage errors.

**Bugs found while porting (in the new test harness, not the CPU)**

- The SBI handler first read the caller mode from the current
  privilege — but the trap already moved the CPU to M, so every
  SBI call looked like an M-mode ECALL and the hello boot failed
  with "SBI call not handled". Fixed by reading MPP (see above);
  pinned by the hello boot test.
- Two test-harness bugs, both in `virtio.rs` tests: the blk status
  byte was laid out inside the 512-byte data buffer (one zeroed
  byte failed the whole read), and `gpu_cmd` reused avail index 0
  for every command (the device saw nothing new after the first).
  Fixed with non-overlapping buffers and a fresh avail index per
  submit.

**Verification**

- `cargo test --workspace`: **224 passed, 0 failed** (rv-core 122
  unchanged, rv-linux-user lib 23, corpus 12, fuzz 1, rv-cli hello
  7, rv-cli differential 7, rv-cli system 5 new, rv-devices 47
  new) — up from 172. New coverage: UART registers + IRQ
  drop-on-drain, CLINT mtime/mtimecmp + byte access, PLIC
  claim/threshold/contexts, framebuffer pixels + resize, virtio
  transport registers, blk read/write/past-end, gpu 2D
  create/scanout/transfer + display-info + 3D rejection, input
  event delivery, system-bus routing incl. unmapped MMIO faults,
  SBI putchar/DBCN/TIME/BASE/HSM/IPI/RFNC/unknown-EID, DTB header,
  kernel flat-Image layout (entry, DTB magic, initrd placement,
  handoff registers), MTI forward + suppression + re-arm, trap-to-
  zero and EBREAK failure paths.
- **Hello-boot gate (direct runs of the built binary):**
  `rv64-emu --system sample/hello/hello.elf` prints exactly
  `hello from rv64emu\r\nsbi: hello\r\ndbcn: hello\r\n` to stdout,
  exit 0 — verified byte-identical (`od -c`) and by the
  `system_boots_hello_elf_and_prints_three_lines` CLI test.
- `cargo test -p rv-cli`: **19 passed** — hello gate intact.
- `cargo clippy --workspace --all-targets`: **0 warnings,
  0 errors**.
- `cargo fmt --check`: clean.

**Known limits / deferred**

- **Debian kernel boot (stretch goal): NOT attempted — no kernel
  image exists in the sandbox.** Searched the whole workspace: no
  vmlinuz, flat Image, or initrd anywhere (the proven core's
  README says its test image is the Debian trixie riscv64 netboot
  kernel, downloaded from deb.debian.org, and is not checked in).
  The kernel path itself is exercised by tests with a synthetic
  flat Image (magic detection, 0x80200000 load, DTB + initrd
  placement, S-mode handoff), and the proven core's own README
  records that the real kernel stalls before any UART output even
  in its harness — so a download would most likely reproduce a
  known stall, not a boot. A real kernel boot remains unproven on
  this emulator.
- The timer-interrupt forward is minimal M firmware: it forwards
  MTI/MEI/MSI to the S-level bits. A guest that enables M-context
  PLIC sources with no mtvec installed will spin on the forward
  (it fails only on unforwardable causes); a real M-mode guest is
  expected to install its own mtvec.
- The pump drives STIP level-wise from the timer (not only via the
  forward), so a kernel that never calls SBI set_timer after
  handling STI would retake STI — Linux always re-arms via
  set_timer, which clears it.
- `FlatMemory` still faults on misaligned multi-byte accesses;
  the system bus does not (byte-wise, like the proven core).
- No multi-hart: HSM hart_get_status returns started only for
  hart 0; IPI/RFNC are no-ops.

## Round 6 — complete (6a traps + Sv39, 6b devices + SBI + boot, 2026-12-04)

Round 6a (trap machinery, taken traps, delegation, interrupt
priority, WFI, Sv39 translation) + Round 6b (above) together: the
full-system half of `rv64-emu` — a CPU that takes traps and
interrupts, an Sv39 MMU, real devices on a QEMU-`virt`-like bus,
an SBI handler, a DTB builder, and a system runner that boots a
bare-metal ELF to a halt and can load a Linux kernel with the
OpenSBI-style handoff. Test counts: **224 passed, 0 failed**
(rv-core 122, rv-linux-user lib 23, corpus 12, fuzz 1, rv-cli 19,
rv-devices 47), up from 145 at the start of Round 6 (172 after
6a, 224 after 6b). Clippy 0 warnings, fmt clean, hello gate intact
in both user mode (`hello from rv64-emu`, exit 0) and system mode
(three UART lines, exit 0).

**Known limits (whole of Round 6)**

- Debian kernel boot unproven (see 6b stretch note above): no
  kernel image in the sandbox; the kernel path is tested only with
  a synthetic flat Image.
- No TLB is cached, so SFENCE.VMA is a pure no-op.
- `FlatMemory` still faults on misaligned multi-byte accesses; no
  real cross-compiled Linux binary run yet (same limits as
  Rounds 2–5).
- Virtio IRQs are unwired (guests poll); virtio-gpu is 2D only.
