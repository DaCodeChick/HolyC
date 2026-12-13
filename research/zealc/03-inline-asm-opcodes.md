# 03 — Integrated Assembler and Opcode-Table Differences

Scope: `asm { }` blocks, the `OpCodes.DD` opcode/keyword tables, the AOT
assembler (`Asm.ZC`), the un-assembler (`UAsm.ZC`), table initialization
(`AsmInit.ZC`), and the CPU/OS prerequisites they imply. Classification tags per
`02`. Nothing here was executed; all expectations are Source-derived or Inferred.

## ZC-INS-01 — Opcode table growth: 325 → 572 entries  [INLINE-ASM]

- `^OPCODE` line counts: TempleOS `Compiler/OpCodes.DD` = **325**; ZealOS
  `src/Compiler/OpCodes.DD` = **572** (Verified by grep count).
- **Removals: exactly four names** — `PUSHAW`, `POPAW`, `PUSHFW`, `POPFW`
  (Verified by `comm -23` on opcode names). They were *renamed*, not deleted
  (ChangeLog.DD:574, Zenith 1.0, 02/19/20):

| HolyC mnemonic (16-bit form) | ZealC mnemonic | Encoding | Citations |
|---|---|---|---|
| `PUSHAW 0x60,16` | `PUSHA 0x60,16` | push all, 16-bit operand | TOS `OpCodes.DD`:231 ↔ Zeal `OpCodes.DD`:239 |
| `PUSHAD 0x60,32` | `PUSHAD 0x60,32` | (unchanged) | TOS :232 ↔ Zeal :240 |
| `PUSHFW 0x9C,16` | `PUSHF 0x9C,16` | push flags, 16-bit | TOS :233 ↔ Zeal :241 |
| `PUSHFD 0x9C,32` | `PUSHFD 0x9C,32` | (unchanged) | TOS :234 region ↔ Zeal :242 |
| `POPAW 0x61,16` | `POPA 0x61,16` | pop all, 16-bit | TOS :247 ↔ Zeal :255 |
| `POPAD 0x61,32` | `POPAD 0x61,32` | (unchanged) | TOS :248 ↔ Zeal :256 |
| `POPFW 0x9D,16` | `POPF 0x9D,16` | pop flags, 16-bit | TOS :249 ↔ Zeal :257 |
| `POPDF 0x9D,32` | `POPDF 0x9D,32` | (unchanged) | TOS :250 region ↔ Zeal :258 |

- **Observable effect:** `asm{pushfw}` assembles in HolyC, is an unknown opcode
  in ZealC; `asm{pushf}` is unknown in HolyC, assembles in ZealC. Same for
  `pushaw/popa/pushf/popa/...`. 32-bit `pushad/popad` unaffected.
- **Additions:** ~247 SSE instructions ("Added almost all SSE instructions to
  OpCodes.DD. SSE instructions operating on MMX registers were not implemented."
  — ChangeLog.DD:176, 10/18/21). Example: `OPCODE ADDSD 0xF2 0x0F 0x58,/R XMM
  XMM64;` (ZealOS `OpCodes.DD`:351). TempleOS has **no** SSE opcodes at all
  (Verified: `ADDSD`, `MOVAPS`, `MOVSD_SSE` absent from TOS table).
- Conformance: amends `HC-STM-17`/`HC-ARC-*` asm-block expectations. Test cases
  TZ-13/TZ-14.
- Evidence: Source-derived; set comparisons Verified.

## ZC-INS-02 — XMM register symbols: 8 → 16  [INLINE-ASM]

- TempleOS `OpCodes.DD` defines `XMM0–XMM7` (8 `^XMM XMM` lines); ZealOS defines
  `XMM0–XMM15` (16 lines; `XMM8`:139, `XMM15`:146) (Verified by grep).
- Provenance: ChangeLog.DD:511 (02/23/20, Zenith era).
- `ST_XMM_REGS` (unassembly name list) expanded accordingly:
  `CInit.HC`:225–226 (`XMM0\0…\0XMM7\0`) → `CInit.ZC`:366+ (XMM0–XMM15).
- Conformance: register-symbol availability in `asm{}` and in unassembly output.

## ZC-INS-03 — XMM/MM argument types: implemented vs. "Not implemented"  [INLINE-ASM]

- `TempleOS/Kernel/KernelA.HH`:1948–1956: `ARGT_MM 48`, `ARGT_MM32 49`,
  `ARGT_MM64 50`, `ARGT_XMM 51`, `ARGT_XMM32 52`, `ARGT_XMM64 53`,
  `ARGT_XMM128 54`, `ARGT_XMM0 55` — **all eight** carry `// Not implemented`.
- `ZealOS/src/Kernel/KernelA.HH`:2123–2131: MMX types 48–50 remain
  `// Not implemented`; **`ARGT_XMM 51` … `ARGT_XMM0 55` comments removed** —
  implemented (Verified by direct compare).
- Register-operand sizing in `ParseAsmArg` (ZealOS `Asm.ZC`:58–81) vs
  `PrsAsmArg` (TempleOS `Asm.HC`:76–82):
  - TempleOS: `REGT_FSTK / REGT_MM / REGT_XMM` all set `arg->size = 8`.
  - ZealOS: `REGT_R64 / REGT_FSTACK / REGT_MM` → `arg->size = 8`;
    **`REGT_XMM` → `arg->size = 16`** (`Asm.ZC`:79–81).
  - Observable: an XMM register operand in `asm{}` is a 128-bit operand in
    ZealC; in HolyC it was an 8-byte placeholder within a non-implemented path.
- `REGT_FSTK` → `REGT_FSTACK` (value 6, unchanged) — rename.

## ZC-INS-04 — Third-operand (SSE) encoding support  [INLINE-ASM]

ZealOS-only plumbing, all in the assembler path:

- `CInst` widened: `opcode_cnt`→`opcode_count`, `opcode[4]`→`opcode[8]`,
  new `arg3`, `size3` fields (`TempleOS/Kernel/KernelA.HH`:1754–1762 ↔
  `ZealOS/src/Kernel/KernelA.HH`:1929–1937). ChangeLog.DD:174 (10/18/21):
  "Increased CInst opcode size from 4 to 8" (multi-byte SSE prefixes + 3-operand
  encodings need it).
- `Asm.ZC`: `XMM_IND_MASK`/`XMM_MASK`/`XMM_ALL_MASK` (`Asm.ZC`:221–223) OR-ed
  into the per-operand-kind acceptance masks (`Asm.ZC`:270, and the `res &= …`
  lines through the operand-resolution function); `arg3`/`arg3mask`/`tmpa3`
  threaded through `AsmMakeArg`; `isXMM/isXMM1/isXMM2` predicates
  (`ARGT_XMM <= argN <= ARGT_XMM0`); ModrM reg-field fixups for XMM operands
  (`if (isXMM2) cur.ModrM &= 0xFE;` and the reg/rm swap for XMM–XMM ops);
  REX bit-8 (R8–R15) handling extended to XMM8–15 ranges; third-operand immediate
  byte copy (`argcount > 2 && (arg3 == ARGT_IMM8 || arg3 == ARGT_UIMM8)`).
- `AsmInit.ZC`: `cmp.size_arg_mask[16] = 0xF8000000000000` (:77) extends the
  size-argument mask table from 8 to 16 entries, with 128-bit sizing paths at
  :154, :170; `arg3` parsing added.
- `UAsm.ZC` (un-assembler): `arg3`/`arg3_st[512]`/`arg3_size`, 128-bit operand
  reporting (`reloced_argN_size == 128` → `ST_XMM_REGS` names), `isXMM`
  predicates, `RM1 & 7 == 4` XMM SIB handling, an `sse_check_jump` label, and a
  re-lookup through `InstEntryFind` on `OC_OP_SIZE_PREFIX` (0x66) bytes.
- **Documented tradeoff (ChangeLog.DD:177):** the 0x66-prefix unassembly fix and
  duplicate-REX prevention come with the restriction that "0x66, 0xF2, or 0xF3
  prefixed SSE opcodes can only use XMM0-XMM7 RAX-RDI". Enforced in code by the
  "SSE kludge" condition `!(isXMM && (tmpins->opcode[0] == 0x66 || 0xF3 || 0xF2))`
  guarding REX emission (`Asm.ZC`:1024–1028).
  **Observable:** an `asm{}` source naming XMM8–XMM15 (or R8–R15 as the general
  registers) on a 0x66/F2/F3-prefixed SSE instruction does not get the needed
  REX byte — the encoding is wrong/limited. This is a documented assembler
  limitation, not a silent language change.
- **Known issues as documented at integration time (ChangeLog.DD:187, 10/07/21,
  "Current bugs"):** (a) un-assembling SSE instructions using non-128-bit vars
  incorrectly reports U128; (b) `MOVHLPS`/`MOVLHPS` 2nd operand is *defined* as
  `XMM128` to hack ModrM order (operands "should be XMM XMM"); (c) `MOVSD` name
  clash → the SSE variant is named **`MOVSD_SSE`** (ZealOS `OpCodes.DD`:280;
  string-move `MOVSD 0xA5,32` remains at :1204, TOS :880).
  **Audit-pass status (U3):** (b) and (c) **still stand at HEAD** —
  `OPCODE MOVLHPS 0x0F 0x16,/R XMM XMM128; // 2nd arg kludge` and
  `OPCODE MOVHLPS 0x0F 0x12,/R XMM XMM128; // 2nd arg kludge`
  (`OpCodes.DD`:315–316; Verified by grep — the kludge was never fixed, only
  annotated inline). (a) remains **Unresolved** (needs execution); U6's closure
  (no semantic compiler commits after the ChangeLog horizon) makes a silent
  post-2023 fix impossible, but a pre-03/22/23 fix without an entry cannot be
  ruled out.
- TODO noted at integration: "add U128 and XMM register allocation support, find
  way to ensure 16-byte aligned stack to use aligned SSE instructions"
  (ChangeLog.DD:187) — i.e., no XMM register allocator existed as of that entry.
- **XMM8–15 encoding mechanism (audit pass, U10 partially resolved):** REX bits
  are derived from register *numbers* with no hard 0–7 clamp —
  `if (tmpa1->reg1 & 15 > 7) cur.REX |= 1;` (REX.R) on the reg-field path
  (`Asm.ZC`:618–620) and rm/SIB paths (:651–654; REX.X `|= 2` for the SIB
  index :672–675); `REX |= 8` (REX.B) for `ARGT_R64/RM64/M64` (:631);
  `has_REX` forced for register ids ≥ 20 (:621–622 region); the XMM-class mask
  `cmp.size_arg_mask[16] = 0xF8000000000000` (bits 51–55 = `ARGT_XMM`…
  `ARGT_XMM0`) at `AsmInit.ZC`:77 is consumed at `Asm.ZC`:268. Acceptance is
  therefore opcode-table-driven: any opcode defining an `XMM` operand accepts
  XMM0–XMM15, except the documented 0x66/F2/F3 restriction above. The
  per-opcode matrix and field-level REX correctness in the rm/memory paths
  (`Asm.ZC`:640–680) remain unverified (execution or exhaustive trace).
- Evidence: Source-derived (all sites read); limitation behavior Inferred from
  the guard condition.

## ZC-INS-05 — `OpCodes.DD` line-type vocabulary: `FSTK` → `FSTACK`  [INLINE-ASM, file-format]

- `AsmInit` parses `OpCodes.DD` itself; the line-type identifier list is
  `"NONE\0R8\0R16\0R32\0R64\0SEG\0FSTK\0MM\0XMM\0OPCODE\0KEYWORD\0ASM_KEYWORD\0"`
  (`AsmInit.HC`:77–78) → `"…SEG\0FSTACK\0MM\0XMM\0…"` (`AsmInit.ZC`:90).
- **This is the OpCodes.DD file format vocabulary, not HolyC source syntax.**
  Observable only to out-of-tree opcode tables using the `FSTK` line-type column.
- Also: the table is now read from `"OpCodes.DD"` instead of `"OpCodes.DD.Z"`
  (`AsmInit.HC`:71 ↔ `AsmInit.ZC`:83) — compression-suffix removal (`04` §2).
- Evidence: Source-derived.

## ZC-INS-06 — `BINFILE` → `BINLOAD` asm keyword  [INLINE-ASM]

- `ASM_KEYWORD BINFILE 88` → `ASM_KEYWORD BINLOAD 88` (same id 88;
  `CompilerA.HH`:312/313 both trees; sole `ASM_KEYWORD` delta — Verified).
- Handler renamed `U0 PrsBinFile(CCmpCtrl*)` (`Asm.HC`:888, dispatch
  `Asm.HC`:987) → `U0 ParseBinLoad(CCompCtrl*)` (`Asm.ZC`:1148, dispatch
  `Asm.ZC`:1262–1263 `case AKW_BINLOAD:`).
- Behavior identical: expects a string, `ExtDft/ExtDefault(cc->cur_str,"BIN")`
  (default extension **still `BIN`** in both — `Asm.HC`:894 ↔ `Asm.ZC`:1155),
  `FileRead`, embeds the bytes.
- Provenance: part of the `.BIN→.ZXE` rename wave, ChangeLog.DD:96–99 (01/28/22)
  (`R("BINFILE","BINLOAD","-i")`).
- **Observable:** `asm{ … BINFILE "x"; … }` fails in ZealC (unknown keyword);
  `BINLOAD` fails in HolyC.
- Evidence: Source-derived.

## ZC-INS-07 — `KEYWORD` table unchanged  [INLINE-ASM]

- 48 `KEYWORD` entries, identical spellings and ids in both trees (Verified),
  including `default 24`. The keyword *spelling* set of the language and the asm
  block vocabulary (beyond `BINFILE`→`BINLOAD`) are unchanged.

## ZC-INS-08 — CPU/OS prerequisites for the new instructions  [ARCH]

- **ZealOS kernel enables SSE state at boot** (`src/Kernel/KStart64.ZC`:4–15):
  `MOV_RAX_CR4; BTS RAX, CR4f_OSFXSR; MOV_CR4_RAX` ("Set required bits for SSE
  instruction execution"), `MOV_EAX_CR0; BTR RAX, CR0f_EM; BTR RAX, CR0f_MP;
  BTS RAX, CR0f_NE` (:13), `FNINIT` (:15). The named bit defines are
  ZealOS-only additions (`KernelA.HH`: CR0f_PE 0 … CR0f_PG 31 in the
  "Processor" section; `CR4f_OSFXSR 9 //FXSAVE/FXRSTOR support enabled` :360;
  `CR4F_OSFXSR (1 << CR4f_OSFXSR)` :364). Provenance: ChangeLog.DD:565
  (02/19/20, Zenith 1.0): "Enabled the execution of SSE instructions. No actual
  SSE implementation in assembler yet, however."
- **TempleOS kernel does not** (`Kernel/KStart64.HC`:43–46): `MOV_EAX_CR4;
  OR EAX,0xB0; MOV_CR4_EAX` — bits 4/5/7 (DE/PAE/PSE) only; `CR4.OSFXSR` (bit 9)
  unset.
- Consequence: even where ZealC *assembles* SSE/`POPCNT` encodings (assembly is
  host-architecture-independent compiler behavior), *executing* them requires
  (a) a CPU with FXSAVE/XRSTOR (SSE) and, for `POPCNT`, SSE4.2-class support,
  and (b) an OS that has set `CR4.OSFXSR` etc. ZealOS's boot code does the
  latter; TempleOS's does not.
- **No CPUID feature gating exists (audit pass, U4 resolved — Source-derived):**
  a CPUID wrapper exists (`CPUId`, `KernelB.HH`:215; asm `_CPUID::`
  `KUtils.ZC`:409–425), but its only kernel callers are `KMain.ZC`:6
  (leaf 1 → `sys_cache_line_width` — geometry, not a gate) and
  `MultiProc.ZC`:235–236 (X2APIC check only, `CPUID_1_ECX_X2APIC`
  `KernelA.HH`:642). The `ST_CPUID_1_EDX/ECX_FLAGS` define lists
  (`KDefine.ZC`:505, 540) are diagnostic name tables. `FXSAVE` executes
  unconditionally at boot (`KStart64.ZC`:17) and on every context switch
  (`Sched.ZC`:92); `IC_POPCNT` emission is unconditional in the compiler, and
  **no in-tree code calls `PopCount`** (Verified: whole-`src` grep finds only
  the declaration `KernelB.HH`:18 and the folder `OptPass012.ZC`). ⚠ Inferred:
  ZealOS needs FXSAVE-capable hardware to boot (any x86-64-era CPU qualifies);
  `PopCount` faults with #UD on the first call if the CPU lacks POPCNT — the
  kernel itself never calls it, so boot does not require POPCNT hardware.
- All `HC-ARC-*` architecture requirements (`../holyc/conformance/07-architecture.md`)
  otherwise carry over: the compiler targets x86-64 in both trees; `USE64`/`USE32`
  asm directives, `I32`/`U8*` pointer forms, etc. unchanged.
- Evidence: Source-derived; hardware-behavior claims Inferred and ⚠-flagged in
  test cases.

## ZC-INS-09 — What did NOT change in the asm subsystem  [INLINE-ASM]

- `AsmLib`, `AsmResolve`: 0 structural diff (`01` §4).
- `IC_ADD_RSP`/`IC_ADD_RSP1` stack-adjustment ICs (0x55/0x56): unchanged.
- `asm{}` statement parsing (`ParseStatement` 0-diff): `asm{}` block recognition,
  global asm blocks, `USE64`/`USE32` directives unchanged (`HC-STM-17` holds).
- `ArgT`/`REGT` enum *values* unchanged (renames only, ZC-DIFF-16 pattern).
- Evidence: Verified (diff) + Source-derived.
