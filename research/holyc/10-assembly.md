# 10 — Integrated assembly

## 10.1 Overview

**Verified** (`Doc/Asm.DD`): "See ::/Compiler/OpCodes.DD for opcodes. They're not
standard. Some invalid insts are not flagged and some valid insts are not implemented.
16-bit asm support is limited."

**Verified** (`Doc/GuideLines.DD`): "Assembly Language — See ::/Doc/Asm.DD."

**Verified** (`Doc/HolyC.DD`): the `$$` operator refers to the current instruction
address. The "raises a base to a power" operator is the backtick `` ` ``, not `$$`.
The `$$` in asm is the current instruction address (`aotc->rip`).

## 10.2 Syntax

**Verified** (`Doc/Asm.DD`):
```
ADD	RAX,I64 FS:DISP[RSI+RDI*8]
ADD	RAX,I64 [DISP]
```

**Verified** (`Doc/Asm.DD`):
```
$$
```
"Current compiler output pos (inst ptr). Even works in HolyC expressions."

```
$$ works in classes.
  class MyFun
  {
    $$=-16;
    I64 local1;
    I64 local2;
    $$=$$+256;
    I64 crazy;
  };
```

**Verified** (`Doc/Asm.DD`):
- `LABEL::` — defines an exported global label.
- `LABEL:` — defines a non-exported global label.
- `@@LABEL:` — defines a local label with scope valid between two global labels.
- `DU8`, `DU16`, `DU32`, `DU64` — define BYTE, WORD, DWORD, or QWORD. Can be used
  with `DUP()` and ASCII strings. For your convenience, the ASCII strings do not have
  terminating zeros. Define cmds must end with a semicolon.
- `USE16`, `USE32`, `USE64` — set segment size.
- `IMPORT` sym1name, sym2name; — import a system symbol.
- `LIST`, `NOLIST` — list/no-list asm output.
- `ALIGN num, fill_byte` — align to num boundary and fill with fill_byte.
- `ORG num` — set code addr for JIT or set module Load() addr — has 32-byte CBinFile
  header and patch table trailing.
- `BINFILE "FileName.BIN";` — embed a binary file.

## 10.3 Opcodes

**Verified** (`Compiler/OpCodes.DD`): 325 `OPCODE` entries. The opcodes are
non-standard — TempleOS uses nonstandard opcodes to make the assembler simpler.
For opcodes that can have different numbers of args, they are separated out
(e.g. `IMUL` and `IMUL2`). The assembler will not report certain invalid forms.

**Verified** (`Compiler/OpCodes.DD` lines ~1–30):
"TempleOS uses nonstandard opcodes. Asm is kind-of a bonus and I made changes to
make the assembler simpler. For opcodes which can have different numbers of args, I
separated them out -- Like IMUL and IMUL2. The assembler will not report certain
invalid forms. Get an Intel datasheet and learn which forms are valid."

**Verified** (`Compiler/OpCodes.DD` lines ~1–30): the `$$` = `IEF_ENDING_ZERO`
(Ending zero for ENTER).

**Verified** (`Compiler/OpCodes.DD` lines ~10–30):
- `'!'` = `IEF_DONT_SWITCH_MODES`
- `'&'` = `IEF_DFT`
- `'%'` = `IEF_NOT_IN_64_BIT` (Not Allowed in 64-bit)
- `'='` = `IEF_48_REX` (Rex 0x48 only if in 64-bit mode)
- `` ` `` = `IEF_REX_ONLY_R8_R15`
- `'^'` = `IEF_REX_XOR_LIKE`
- `'*'` = `IEF_STI_LIKE` (Floating STI-like for UAsm)
- `'$$'` = `IEF_ENDING_ZERO` (Ending zero for ENTER)

## 10.4 Labels

**Verified** (`Doc/Asm.DD`):
- `LABEL::` — exported global label.
- `LABEL:` — non-exported global label.
- `@@LABEL:` — local label with scope valid between two global labels.
- `@@` prefix is required for local labels.

**Source-derived** (`Compiler/Asm.HC` lines ~1100–1110):
- `@@` labels are added to the local hash table (`cc->htc.local_hash_table`).
- `@@` labels cannot be exported (the `TK_DBL_COLON` is rejected).
- Non-`@@` labels are added to the global hash table.
- A label with `::` is marked as `HTF_EXPORT`.

## 10.5 `RET1` and `IRET`

**Verified** (`Compiler/OpCodes.DD` lines ~961–962):
```
OPCODE RET 0xC3;
OPCODE RET1 0xC2, IW IMM16;
```

**Verified** (`Doc/GuideLines.DD`):
```
"RET1	16	//remove two args"
```

**Verified** (`Compiler/OpCodes.DD` line ~824):
```
OPCODE IRET 0xCF, 32=;
```

## 10.6 `USE16` / `USE32` / `USE64`

**Verified** (`Doc/Asm.DD`): `USE16`, `USE32`, `USE64` — set segment size.
**Source-derived** (`Compiler/Asm.HC` lines ~996–1005):
```
case AKW_USE16:
  aotc->seg_size=16;
  break;
case AKW_USE32:
  aotc->seg_size=32;
  break;
case AKW_USE64:
  aotc->seg_size=64;
  break;
```

## 10.7 `ALIGN` and `ORG`

**Verified** (`Doc/Asm.DD`):
- `ALIGN num, fill_byte` — align to num boundary and fill with fill_byte.
- `ORG num` — set code addr for JIT or set module Load() addr.

**Source-derived** (`Compiler/Asm.HC` lines ~950–975):
- `ALIGN` — requires a power-of-two alignment; `i=CeilU64(aotc->rip,i)`; the fill byte
  is written for the gap.
- `ALIGN` in JIT mode is limited to 8 (`LexExcept(cc,"In JIT mode, max ALIGN is 8 ")`).
- `ORG` — sets the code address for the JIT or the module Load() address. Must be at
  the beginning of the asm block (`LexExcept(cc,"ORG must be at beginning ")`).

## 10.8 `DU8` / `DU16` / `DU32` / `DU64`

**Verified** (`Doc/Asm.DD`): "DU8, DU16, DU32, DU64 — Define BYTE, WORD, DWORD or QWORD.
Can be used with DUP() and ASCII strings. For your convenience, the ASCII strings do
not have terminating zeros. Define cmds must end with a semicolon."

**Source-derived** (`Compiler/Asm.HC`, `PrsAsmDefine()`):
- `DU8`/`DU16`/`DU32`/`DU64` — emit a byte/word/dword/qword.
- ASCII strings do not have terminating zeros.

## 10.9 `DUP()`

**Verified** (`Doc/Asm.DD`): "Can be used with DUP() and ASCII strings."

## 10.10 `IMPORT`

**Verified** (`Doc/Asm.DD`): "IMPORT sym1name, sym2name;"

**Source-derived** (`Compiler/Asm.HC` lines ~928–945):
- `IMPORT` — imports a system symbol. The symbol is stored in the global hash table
  with `HTF_IMPORT` flag.
- `IMPORT` requires `;` at the end.

## 10.11 `BINFILE`

**Verified** (`Doc/Asm.DD`): "BINFILE \"FileName.BIN\";"

**Source-derived** (`Compiler/Asm.HC`, `PrsBinFile()`, lines ~888–902):
- `BINFILE` — embeds a binary file into the code. The file is read via `FileRead()`
  and the bytes are stored in the code.

## 10.12 `LIST` / `NOLIST`

**Verified** (`Doc/Asm.DD`): "LIST, NOLIST"

**Source-derived** (`Compiler/Asm.HC` lines ~990–995):
- `LIST` — enables asm output.
- `NOLIST` — disables asm output.

## 10.13 `$$` in asm

**Verified** (`Doc/Asm.DD`): "`$$` Current compiler output pos (inst ptr). Even works
in HolyC expressions."

**Source-derived** (`Compiler/PrsExp.HC` lines ~705–720):
- `$$` in an asm block yields the asm instruction pointer (`aotc->rip`).

## 10.14 `.BIN` format

**Verified** (`Kernel/KernelA.HH` lines ~383–431):
```
class CBinFile
{
  U16	jmp;
  U8	module_align_bits,
	reserved;
  U32	bin_signature;
  I64	org,
	patch_table_offset,
	file_size;
};
```

**Verified** (`Kernel/KernelA.HH` lines ~383–431): the `.BIN` file has a 32-byte
`CBinFile` header and a patch table trailing.

**Verified** (`Kernel/KernelA.HH` lines ~383–431):
- `BIN_SIGNATURE_VAL = 'TOSB'`.
- The `jmp` field is `0xEB + 256*(sizeof(CBinFile)-2)` — a jump instruction that
  skips the header.

## 10.15 `RET1` and `IRET`

**Verified** (`Compiler/OpCodes.DD` lines ~961–962):
```
OPCODE RET 0xC3;
OPCODE RET1 0xC2, IW IMM16;
```

**Verified** (`Compiler/OpCodes.DD` line ~824):
```
OPCODE IRET 0xCF, 32=;
```

## 10.16 `PUSH_C_REGS` / `POP_C_REGS`

**Verified** (`Doc/GuideLines.DD`): "See Compiler Reg Masks (REGG_LOCAL_VARS),
PUSH_C_REGS and POP_C_REGS."

**Verified** (`Compiler/AsmInit.HC`): `PUSH_C_REGS` and `POP_C_REGS` are asm macros
that push/pop the C-clobbered regs.

## 10.17 Undocumented behaviors

- The asm block is compiled separately via `CmpJoin(cc,CMPF_ASM_BLK)` and the result
  is inserted as an `IC_ASM` intermediate code.
- The `@@` local label has scope valid between two global labels.
- The `@@` local label cannot be exported (the `TK_DBL_COLON` is rejected).
- The `IMPORT` keyword requires a `;` at the end.
- The `ALIGN` keyword in JIT mode is limited to 8.
- The `ORG` keyword must be at the beginning of the asm block.
- The `BINFILE` keyword embeds a binary file into the code.
- The `DU8`/`DU16`/`DU32`/`DU64` keywords emit a byte/word/dword/qword.
- The `DUP()` keyword is used with `DU8`/`DU16`/`DU32`/`DU64` to emit repeated bytes.
