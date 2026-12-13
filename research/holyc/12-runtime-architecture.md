# 12 — Runtime, OS, and architecture dependencies

## 12.1 OS assumptions

**Verified** (`ReadMe.TXT`): "TempleOS is 64-bit and will not run on 32-bit hardware."

**Verified** (`ReadMe.TXT`): "TempleOS requires 512 Meg of RAM minimum."

**Verified** (`ReadMe.TXT`): "TempleOS files are compressed and the source code can only
be compiled by the TempleOS compiler... which is available when you boot the CD/DVD.
TempleOS is 100% open source with all source present."

**Verified** (`ReadMe.TXT`): "The source code can also be found at the TempleOS web site,
http://www.templeos.org but cannot be compiled outside TempleOS because it's HolyC,
a nonstandard C/C++ dialect, and asm."

**Verified** (`Doc/Glossary.DD`): "Mainline TempleOS development starts with a fully
bootstrapped kernel, compiler and shell. You probably don't want to look at the
bootstrap code."

**Verified** (`Doc/GuideLines.DD`): "There is no way to unload except by killing the
task."

## 12.2 Task model

**Verified** (`Doc/Welcome.DD`): "TempleOS is a x86_64, multi-cored, non-preemptive
multi-tasking, ring-0-only, single-address_mapped (identity-mapped), operating system
for recreational programming."

**Verified** (`Doc/Strategy.DD`): "The Scheduler is for home systems. It is not
preemptive. Disk requests are not broken-up, so sharing is bad. It's wonderfully
simple."

**Verified** (`Kernel/KernelA.HH` lines ~3229–3244):
```
#define TASKf_TASK_LOCK		0
#define TASKf_KILL_TASK		1
#define TASKf_SUSPENDED		2
#define TASKf_IDLE		3
#define TASKf_CMD_LINE_PMT	4
#define TASKf_INPUT_FILTER_TASK	5
#define TASKf_FILTER_INPUT	6
#define TASKf_HAS_SONG		7
#define TASKf_DISABLE_BPTS	8
#define TASKf_AWAITING_MSG	9
#define TASKf_BREAK_LOCKED	10
#define TASKf_PENDING_BREAK	11
#define TASKf_BREAK_TO_SHIFT_ESC 12
#define TASKf_KILL_AFTER_DBG	13
#define TASKf_NONTIMER_RAND	14
```

**Verified** (`Kernel/KernelA.HH`): `CTask` is a class with a `last_fun` field (the
last function defined — used by `LastFun()`), a `last_except` field (the exception
stack head), and a `hash_table` field (the hash sym table).

## 12.3 Hash sym tables

**Verified** (`Doc/GuideLines.DD`): "Hash Sym Tables — Basically, syms are placed into
hash tables and child process hash tables are chained to parents. This provides scopes
for vars and functions."

**Verified** (`Doc/ScopingLinkage.DD`): "JIT uses the current task's hash sym table
and its parent tasks' tables. Syms are fetched from parent tasks' tables if not
found locally in the current task's table."

**Verified** (`Kernel/KernelA.HH`): `CHashSrcSym` is the base class for `CHashClass`,
`CHashFun`, `CHashGlblVar`, `CHashDefineStr`, `CHashExport`, `CHashImport`.

## 12.4 `.BIN` file format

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
`CBinFile` header (packed, no alignment) and a patch table trailing.

**Verified** (`Kernel/KernelA.HH` lines ~383–431):
- `BIN_SIGNATURE_VAL = 'TOSB'`.
- The `jmp` field is `0xEB + 256*(sizeof(CBinFile)-2)` — a jump instruction that
  skips the header.

## 12.5 AOT vs JIT

**Verified** (`Doc/Glossary.DD`):
- **AOT Compile Mode**: "Ahead-of-Time compiling is conventional compilation mode.
  Do not use AOT, use JIT compiling. In AOT mode, .PRJ files are compiled to .BIN
  files, skipping .OBJ files. After compiling, .BIN files are Load()ed. There is no
  main() routine. Instead, stmts outside functions are automatically executed upon
  loading. There is no way to unload except by killing the task. To invoke AOT Compile
  Mode, Cmp() is used. The Kernel module and compiler are made in AOT compiled mode."
- **JIT Compile Mode**: "In just-in-time mode, the compiler places code and data in
  memory alloced from the heap, incrementally, making them immediately ready for
  in-place execution. This mode is used during cmd line operations. When you #include a
  file, it is compiled function by function and code ends-up all over in the memory,
  at least in the first 2Gig of memory. The ExeFile() routine is the same as #include
  but can be used in programs. The ExePrint() routine will compile and run a string."

## 12.6 The JIT code heap

**Verified** (`Kernel/KernelA.HH` lines ~1807–1808):
```
#define AOT_BIN_BLK_BITS 16
#define AOT_BIN_BLK_SIZE (1<<AOT_BIN_BLK_BITS)
```

**Source-derived** (`Compiler/CMain.HC`, `CmpJoin()`, lines ~35–150):
- In JIT mode, the compiler allocates a new `CAOTBinBlk` (a 64KiB block of code) for
  each compilation unit.

## 12.7 The `.PRJ` file format

**Verified** (`Compiler/CMain.HC` lines ~419–560):
- `Cmp()` compiles a `.PRJ` file to a `.BIN` file.
- The `.PRJ` file is a list of files to include (one per line).

## 12.8 Boot and start

**Verified** (`Doc/Glossary.DD`): "Mainline TempleOS development starts with a fully
bootstrapped kernel, compiler and shell. You probably don't want to look at the
bootstrap code."

**Verified** (`Doc/Features.DD`): "64-bit compiler/assembler for HolyC. Truly compiles,
doesn't interpret. Just-in-Time and Ahead-of-Time compilation. With JIT, no need for
object or exe files."

## 12.9 The `U0` return type

**Verified** (`Doc/HolyC.DD`): "There is no main() function. Any code outside of
functions gets executed upon start-up, in order."

**Verified** (`Doc/Glossary.DD`): "There is no main() routine. Instead, stmts outside
functions are automatically executed upon loading."

## 12.10 Architecture

**Verified** (`Doc/HolyC.DD`): "64-bit CPU. No x86 16-bit or 32-bit support."

**Verified** (`Doc/GuideLines.DD`): "When interacting with HolyC compiled code,
preserve RBP, RSI, RDI, R10-R15 because the compiler uses these for reg vars. You are
free to clobber RAX, RBX, RCX, RDX, R8 and R9. See Compiler Reg Masks
(REGG_LOCAL_VARS), PUSH_C_REGS and POP_C_REGS."

**Verified** (`Kernel/KernelA.HH` lines ~1801–1805):
```
#define REGG_CLOBBERED		0x013F //RAX,RCX,RDX,RBX,R8
#define REGG_SAVED		0x0030 //RBP,RSP
#define REGG_STK_TMP		0x0200 //R9
#define REGG_LOCAL_VARS		0xCCC0 //RSI,RDI,R10,R11,R14,R15
#define REGG_LOCAL_NON_PTR_VARS	0x3000 //R12,R13
```

## 12.11 Pointer width and alignment

**Verified** (`Doc/HolyC.DD`): "All values are extended to 64-bit when accessed.
Intermediate calculations are done with 64-bit values."

**Verified** (`Doc/GuideLines.DD`): "Use I64 instead of smaller int sizes because the
compiler converts everything to 64-bit. Don't use unsigned unless it actually breaks.
A policy of signed keeps it simple so you don't have to agonize over choices."

**Verified** (`Compiler/CInit.HC` lines ~289–302): internal types table lists internal
types with `i` suffix.

## 12.12 Undocumented behaviors

- The `.BIN` file format is a custom format with a 32-byte header and a patch table
  trailing.
- The `jmp` field in the header is `0xEB + 256*(sizeof(CBinFile)-2)` — a jump
  instruction that skips the header.
- The `module_align_bits` field is the maximum `ALIGN` value (in bits) used in the
  module. `j=Bsf(i)` where `i` is the ALIGN value; e.g. `ALIGN 65536` (64KiB) → 16
  (bit position of 65536).
- The `reserved` field is unused.
- The `org` field is the module Load() address.
- The `patch_table_offset` field is the offset of the patch table in the file.
- The `file_size` field is the total size of the file.
