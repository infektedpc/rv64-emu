//! Test-ELF generator: hand-assembled RV64 ELF binaries.
//!
//! There is no riscv64 cross toolchain in the sandbox, so tests and
//! the hello-world gate cannot use a real cross-compiled static musl
//! binary. This module stands in for one: it assembles tiny RV64
//! programs from raw instruction encodings and wraps them in a valid
//! ELF64 little-endian RISC-V file (ET_EXEC, one or more `PT_LOAD`
//! segments) that [`crate::elf`] can load.
//!
//! The encoders here are deliberately minimal and independent of
//! `rv-core`'s decoder — a bug shared between the two would hide
//! itself. Every encoding is checked by the tests that use it (the
//! hello program must print its message and exit with the right
//! code, which exercises AUIPC/ADDI/ECALL end to end).

/// One segment of a generated ELF.
#[derive(Debug, Clone)]
pub struct SegmentSpec {
    /// Guest virtual address (must be page-aligned for the first
    /// segment; later segments are placed at page-aligned file
    /// offsets, so keep them page-aligned too).
    pub vaddr: u64,
    /// `p_flags` (see [`crate::elf::PF_R`] / `PF_W` / `PF_X`).
    pub flags: u32,
    /// File bytes of the segment.
    pub data: Vec<u8>,
    /// Bytes the segment occupies in memory (`>= data.len()`; the
    /// difference is zero-filled `.bss`).
    pub memsz: u64,
}

/// Size of the ELF header plus the program-header table for
/// `phnum` segments. The first `PT_LOAD` segment starts at file
/// offset 0, so its code/data begins at `vaddr + header_size(phnum)`
/// in guest memory — callers must add this to the first segment's
/// `vaddr` when computing `e_entry`.
pub fn header_size(phnum: usize) -> u64 {
    64 + 56 * phnum as u64
}

/// Build an ELF64 LE RISC-V executable with the given segments.
///
/// Layout mirrors a real linker: the ELF header (64 bytes) plus the
/// program-header table sit at the start of the first `PT_LOAD`
/// segment (`p_offset = 0`), and later segments start at
/// page-aligned file offsets. `entry` is the `e_entry` value.
pub fn build_elf(entry: u64, segments: &[SegmentSpec]) -> Vec<u8> {
    assert!(!segments.is_empty(), "build_elf needs at least one segment");
    let phnum = segments.len();
    let header_size = 64 + 56 * phnum;

    // File offsets: first segment starts at 0 (headers included);
    // later segments start at a page-aligned offset.
    let mut offsets: Vec<u64> = Vec::with_capacity(phnum);
    let mut file_size = header_size as u64;
    for (i, seg) in segments.iter().enumerate() {
        if i == 0 {
            offsets.push(0);
            file_size = header_size as u64 + seg.data.len() as u64;
        } else {
            let off = file_size.div_ceil(0x1000) * 0x1000;
            offsets.push(off);
            file_size = off + seg.data.len() as u64;
        }
    }

    let mut elf = vec![0u8; file_size as usize];

    // ELF header.
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 2; // EI_CLASS: 64-bit
    elf[5] = 1; // EI_DATA: little-endian
    elf[6] = 1; // EI_VERSION
    elf[16..18].copy_from_slice(&2u16.to_le_bytes()); // e_type: ET_EXEC
    elf[18..20].copy_from_slice(&243u16.to_le_bytes()); // e_machine: RISC-V
    elf[20..24].copy_from_slice(&1u32.to_le_bytes()); // e_version
    elf[24..32].copy_from_slice(&entry.to_le_bytes()); // e_entry
    elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
    elf[40..48].copy_from_slice(&0u64.to_le_bytes()); // e_shoff
    elf[48..52].copy_from_slice(&0u32.to_le_bytes()); // e_flags
    elf[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
    elf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
    elf[56..58].copy_from_slice(&(phnum as u16).to_le_bytes()); // e_phnum

    // Program headers + segment bytes.
    for (i, seg) in segments.iter().enumerate() {
        let ph = 64 + i * 56;
        let data_off = if i == 0 {
            header_size as u64
        } else {
            offsets[i]
        };
        let filesz = if i == 0 {
            header_size as u64 + seg.data.len() as u64
        } else {
            seg.data.len() as u64
        };
        let memsz = seg.memsz.max(filesz);
        elf[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // p_type: PT_LOAD
        elf[ph + 4..ph + 8].copy_from_slice(&seg.flags.to_le_bytes());
        elf[ph + 8..ph + 16].copy_from_slice(&offsets[i].to_le_bytes()); // p_offset
        elf[ph + 16..ph + 24].copy_from_slice(&seg.vaddr.to_le_bytes()); // p_vaddr
        elf[ph + 24..ph + 32].copy_from_slice(&seg.vaddr.to_le_bytes()); // p_paddr
        elf[ph + 32..ph + 40].copy_from_slice(&filesz.to_le_bytes()); // p_filesz
        elf[ph + 40..ph + 48].copy_from_slice(&memsz.to_le_bytes()); // p_memsz
        elf[ph + 48..ph + 56].copy_from_slice(&0x1000u64.to_le_bytes()); // p_align
        let dst = data_off as usize;
        elf[dst..dst + seg.data.len()].copy_from_slice(&seg.data);
    }
    elf
}

// --- Minimal instruction encoders (register numbers follow the ABI) ---

pub const A0: u32 = 10;
pub const A1: u32 = 11;
pub const A2: u32 = 12;
pub const A7: u32 = 17;

/// `auipc rd, imm20` — `rd = pc + sext(imm20) << 12`.
pub fn auipc(rd: u32, imm20: u32) -> u32 {
    ((imm20 & 0xfffff) << 12) | (rd << 7) | 0x17
}

/// `addi rd, rs1, imm` (12-bit signed immediate; funct3 = 0).
pub fn addi(rd: u32, rs1: u32, imm: i32) -> u32 {
    (((imm as u32) & 0xfff) << 20) | (rs1 << 15) | (rd << 7) | 0x13
}

/// `ecall`.
pub fn ecall() -> u32 {
    0x0000_0073
}

fn words_to_bytes(words: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(words.len() * 4);
    for w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out
}

/// The hello-world message.
pub const HELLO_MSG: &[u8] = b"hello from rv64-emu\n";

/// A minimal static program, loaded at `0x10000`:
///
/// ```text
/// auipc a1, 0            # a1 = pc (0x10000)
/// addi  a1, a1, msg_off  # a1 = address of the message
/// addi  a0, x0, fd       # fd
/// addi  a2, x0, len      # message length
/// addi  a7, x0, 64       # write
/// ecall
/// addi  a0, x0, code     # exit code
/// addi  a7, x0, 93       # exit_group
/// ecall
/// msg: "hello from rv64-emu\n"
/// ```
///
/// `exit_code` is the value passed to `exit_group`, `fd` is the file
/// descriptor the message is written to (1 = stdout, 2 = stderr).
pub fn hello_elf(exit_code: u32, fd: u32) -> Vec<u8> {
    let code_len = 9 * 4; // nine instructions before the message
    let code = words_to_bytes(&[
        auipc(A1, 0),
        addi(A1, A1, code_len),
        addi(A0, 0, fd as i32),
        addi(A2, 0, HELLO_MSG.len() as i32),
        addi(A7, 0, 64),
        ecall(),
        addi(A0, 0, exit_code as i32),
        addi(A7, 0, 93),
        ecall(),
    ]);
    let mut data = code;
    data.extend_from_slice(HELLO_MSG);
    // Entry is the code, which sits past the ELF + program headers
    // inside the first segment (see header_size()).
    let entry = 0x10000 + header_size(1);
    build_elf(
        entry,
        &[SegmentSpec {
            vaddr: 0x10000,
            flags: crate::elf::PF_R | crate::elf::PF_X,
            data,
            memsz: 0, // build_elf clamps to file size
        }],
    )
}
