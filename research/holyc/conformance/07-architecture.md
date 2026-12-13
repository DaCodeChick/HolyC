# HC-ARC — Architecture, Runtime, and OS Dependency Boundaries

This document separates (a) language-level conformance requirements from
(b) x86-64 reference-implementation behavior and (c) TempleOS runtime/OS
dependencies. All Source-derived (revision `c26482b`).

## 1. Architecture-independent language facts

These hold regardless of target instruction set:

- Integer widths: I8/U8=1, I16/U16=2, I32/U32=4, I64/U64=8 bytes; F64=8;
  pointer=8 (HC-TYP-02/06).
- Class layout is packed, no padding (HC-TYP-09).
- `sizeof`/`offset` are compile-time (HC-TYP-10).
- No short-circuit `&&`/`||` semantics (HC-EXP-16a) — this is a *semantic*
  requirement, independent of codegen strategy.
- Precedence table (HC-EXP-01/02).
- Packed char constants up to 8 bytes (HC-LEX-21).
- `switch` requires `end:`; jump-table range ≤ 0xFFFF (HC-STM-05/08).
- No type checking between numeric types (HC-EXP-10).
- Postfix typecasting (HC-TYP-22).
- Single base class max (HC-TYP-08).
- `do..while` requires trailing `;` (HC-STM-03).

## 2. x86-64-specific reference behavior (NOT language requirements)

The reference compiler has exactly one backend. The following are implementation
facts of that backend, recorded so implementers do not mistake them for language:

| Behavior | Evidence | Language status |
|----------|----------|-----------------|
| Calling convention: RAX return; args in registers/stack 8-byte slots; `CALL`/`RET` | `Compiler/OptPass789A.HC`, `Kernel/KernelA.HH` REGG_* | implementation |
| `interrupt` → `REX.W IRET` (0x48 0xCF) | `Compiler/PrsStmt.HC`:1070–1072 | implementation (x86-64 interrupt model) |
| `argpop` → `RET imm16` (0xC2) | `Compiler/OpCodes.DD` RET1 | implementation |
| `lock{}` → LOCK prefixes on RMW insts | `Doc/HolyC.DD`; backend | implementation |
| `|=` on U16 may code 32-bit `Bts` | `Doc/Quirks.DD` | implementation quirk |
| Division truncation toward zero | x86-64 IDIV semantics | implementation (language silent) |
| Register allocation, `noreg` for try/catch | `Compiler/PrsStmt.HC` ~852 | implementation |
| `$$` = instruction address | `Doc/HolyC.DD`:222 | implementation-visible but codegen-defined |
| x86-64 opcode table (325 OPCODEs) | `Compiler/OpCodes.DD` | implementation |
| `.BIN` module format ('TOSB', 32-byte header, patch table) | `Kernel/KernelA.HH`:383–427, `Kernel/KLoad.HC` | implementation (loader ABI) |
| `IRETQ`-based interrupt entry, error-code handling | `Compiler/PrsStmt.HC` | implementation |
| 16-byte stack alignment assumptions in codegen | backend | implementation |

**Conformance rule:** a non-x86-64 implementation satisfies Level 3 by providing
an *observable-behavior agreement* on: arithmetic results, control flow, memory
model (single-threaded per task, non-preemptive), and the documented quirks it
chooses to preserve. Register-level details are exempt.

## 3. Runtime (TempleOS kernel) dependencies

Language features that cannot function without the TempleOS runtime:

- `$$Fs->...` / `$$Gs->...` system-symbol paths (HC-FUN-15) — require
  `Fs->hash_table`, `Fs->except_ch`, `Fs->code_heap`, `Fs->data_heap`.
- `throw()`/`try`/`catch` interop with kernel exception machinery
  (`Kernel/KExcept.HC`).
- Heap functions (`MAlloc`, `Free`, `CAlloc`, `MSize`) — kernel memory manager;
  the *language* does not define heap semantics.
- `Print`/`StrPrint` format engine (`Kernel/StrPrint.HC`) — including the
  `%z`/`%Z` table-lookup formats (HC-STR below) and `%e`/`%g`/`%n` float forms.
- `CDATE_FREQ`-based time (`tS`, `Now`) — kernel clock.
- Task model: non-preemptive multi-tasking, ring-0 only
  (`Doc/Welcome.DD`:3, `Doc/Strategy.DD`:53) — OS-level, not language.

## 4. OS/platform requirements of the reference

- 64-bit x86 only; will not run on 32-bit hardware (`ReadMe.TXT`).
- 512 MB RAM minimum (`ReadMe.TXT`).
- FAT32-ish disk layout; no file locking (`Doc/Quirks.DD`).
- Stack does not grow (no virtual memory) (`Doc/Quirks.DD`).

## 5. String/format semantics (runtime, frequently needed for tests)

- **HC-STR-01.** `%Z` = `DefineSub(argv[cur_arg],argv[cur_arg+1])`: looks up
  entry `cur_arg` in the NUL-separated define-string named by `cur_arg+1`
  (`Kernel/StrPrint.HC`:379–384). `%z` = `LstSub(...)` on a literal list
  (:373–378).
- **HC-STR-02.** The `t` flag sets `PRTF_TRUNCATE` (`Kernel/StrPrint.HC`:283–285);
  with a width, output is truncated to the field width in `OutStr()`
  (:27–28: `if (flags&PRTF_TRUNCATE && i>len) i=len;`). So `%03tZ` prints the
  table entry truncated/padded to 3 chars.
- **HC-STR-03.** Float formats: `%e` (scientific, default len 12), `%g`
  (mixed), `%n` (engineering) — `Kernel/StrPrint.HC`:629–710. `%f`-style fixed
  with decimals via `.<decimals>`.
- **HC-STR-04.** `aux_fmt_num` via `h` prefix (`%h?n` auto SI units, `%h-3n`
  milli, `%h6n` mega) (`Kernel/StrPrint.HC`:291–315; `Doc/Print.DD`:16,22).
