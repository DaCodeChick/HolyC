# 13 — Architecture portability

## 13.1 Architecture-specific behavior

**Verified** (`Doc/HolyC.DD`): "64-bit CPU. No x86 16-bit or 32-bit support."

**Verified** (`Doc/Asm.DD`): "TempleOS uses nonstandard opcodes. Asm is kind-of a bonus
and I made changes to make the assembler simpler. For opcodes which can have different
numbers of args, I separated them out -- Like IMUL and IMUL2. The assembler will not
report certain invalid forms. Get an Intel datasheet and learn which forms are valid."

**Verified** (`Doc/GuideLines.DD`): "When interacting with HolyC compiled code, preserve
RBP, RSI, RDI, R10-R15 because the compiler uses these for reg vars. You are free to
clobber RAX, RBX, RCX, RDX, R8 and R9. See Compiler Reg Masks (REGG_LOCAL_VARS),
PUSH_C_REGS and POP_C_REGS."

**Verified** (`Kernel/KernelA.HH` lines ~1801–1805):
```
#define REGG_CLOBBERED		0x013F //RAX,RCX,RDX,RBX,R8
#define REGG_SAVED		0x0030 //RBP,RSP
#define REGG_STK_TMP		0x0200 //R9
#define REGG_LOCAL_VARS		0xCCC0 //RSI,RDI,R10,R11,R14,R15
#define REGG_LOCAL_NON_PTR_VARS	0x3000 //R12,R13
```

**Verified** (`Kernel/KernelA.HH` lines ~1800–1805):
```
#define REG_RIP		16
#define REG_NONE		32
#define REG_ALLOC		33
#define REG_UNDEF		I8_MIN
```

**Verified** (`Doc/HolyC.DD`): "Use I64 instead of smaller int sizes because the
compiler converts everything to 64-bit."

## 13.2 Pointer width and endianness

**Verified** (`Doc/HolyC.DD`): "All values are extended to 64-bit when accessed.
Intermediate calculations are done with 64-bit values."

**Verified** (`Doc/GuideLines.DD`): "Use I64 instead of smaller int sizes because the
compiler converts everything to 64-bit. Don't use unsigned unless it actually breaks.
A policy of signed keeps it simple so you don't have to agonize over choices."

**Verified** (`Doc/HolyC.DD`): "TempleOS is a 64-bit OS project."

**Verified** (`Kernel/KernelA.HH` lines ~1564–1577):
- `RT_I64` and `RT_PTR` are both 10 (signed to allow negative error codes).
- `RT_F64` is 14.
- `RT_F32` is 12 ("Not implemented").
- `RT_UF32` is 13 ("Fictitious").

**Inferred**: the TempleOS OS uses little-endian x86-64. There is no explicit statement
of endianness in the docs, but the asm opcodes and the `BIN_SIGNATURE_VAL = 'TOSB'`
(stored as 4 bytes in little-endian) imply little-endian.

## 13.3 Alignment

**Source-derived** (`Compiler/PrsVar.HC` lines ~660–670):
- Classes are **packed**, not aligned: each member is placed at `tmpc->size` (the
  current size), and `tmpc->size += member_size * dim.total_cnt`. There is no
  alignment padding between members.
- The only exceptions are `$$=expr;` (explicit offset) and `union` (shared offset).

**Source-derived** (`Compiler/CMain.HC` lines ~525–560):
- The compiler emits `ALIGN` instructions as needed (e.g., for `.BIN` file header
  alignment).
- The `.BIN` file has a `module_align_bits` field (the maximum `ALIGN` value
  used in the module, in bits; `ALIGN 65536` → 16).

**Verified** (`Doc/HolyC.DD`): "There is no F32 float."

## 13.4 Calling conventions

**Verified** (`Doc/GuideLines.DD`): "No args are passed in regs. RAX holds function
return values, of course."

**Verified** (`Doc/GuideLines.DD`): "An unused gap on the stk is left for reg vars."

**Source-derived** (`Compiler/OptPass789A.HC` lines ~700–420):
- `IC_ENTER` — pushes the used reg vars (`ICPushRegs`), sets up the frame.
- `IC_LEAVE` — pops the used reg vars (`ICPopRegs`), `LEAVE` or `POP RBP`, and
  `RET` / `RET imm` / `IRET`.

## 13.5 Registers

**Verified** (`Kernel/KernelA.HH` lines ~1790–1805):
```
#define REG_RSI		6
#define REG_RDI		7
#define REG_R8		8
#define REG_REGS_NUM	16

#define REG_RIP		16	//Used by compiler, not really it's num
#define REG_NONE		32	//noreg flag sets it to this
#define REG_ALLOC		33	//reg flag sets it to this
#define REG_UNDEF		I8_MIN
```

**Verified** (`Kernel/KernelA.HH` lines ~1801–1805):
```
#define REGG_CLOBBERED		0x013F //RAX,RCX,RDX,RBX,R8
#define REGG_SAVED		0x0030 //RBP,RSP
#define REGG_STK_TMP		0x0200 //R9
#define REGG_LOCAL_VARS		0xCCC0 //RSI,RDI,R10,R11,R14,R15
#define REGG_LOCAL_NON_PTR_VARS	0x3000 //R12,R13
```

## 13.6 Memory ordering

**Verified** (`Doc/HolyC.DD`): "lock{} can be used to apply asm LOCK prefixes to code
for safe multicore read-modify-write accesses."

**Verified** (`Doc/GuideLines.DD`): "Preemption is handled by the CPU's interrupt
mechanism. The lock{} feature is used to apply asm LOCK prefixes to code."

## 13.7 Hardware access

**Verified** (`Doc/HolyC.DD`): "asm blocks can access hardware. See PCIInterrupts.HC."

**Verified** (`Demo/Lectures/PCIInterrupts.HC`): the `PCIInterrupts.HC` demo shows
hardware access via `asm { ... }` blocks.

## 13.8 Portability constraints

**Verified** (`Doc/HolyC.DD`): "64-bit CPU. No x86 16-bit or 32-bit support."

**Verified** (`Doc/Asm.DD`): "TempleOS uses nonstandard opcodes."

**Verified** (`Doc/GuideLines.DD`): "When interacting with HolyC compiled code, preserve
RBP, RSI, RDI, R10-R15 because the compiler uses these for reg vars."

**Verified** (`Doc/HolyC.DD`): "The TempleOS kernel is written in HolyC."

**Verified** (`Doc/Glossary.DD`): "The kernel is written in HolyC."

## 13.9 Undocumented behaviors

- The TempleOS OS is x86-64 only. No 32-bit or 16-bit support.
- The asm opcodes are nonstandard — they are not the standard Intel opcodes.
- The `.BIN` file format is custom — not a standard ELF or PE format.
- The `.PRJ` file format is custom — not a standard build system format.
- The `reg` and `noreg` keywords are x86-specific — they refer to x86-64 registers.
- The `interrupt` and `haserrcode` flags are x86-specific — they refer to x86-64
  interrupt handler conventions.
- The `RET1` opcode is an x86-specific extension (`RET imm`).
- The `IRET` opcode is an x86-specific extension.
- The `lock{}` feature applies `LOCK` prefixes to code — an x86-specific feature.
- The `Carry` built-in function (`_intern IC_CARRY`, `KernelB.HH`:251) returns
  the CPU carry flag — an x86-specific feature; flag adjacency between the
  producing operation and the read is an implicit IC-machine contract
  (attribution corrected 2026-12-12, see `AUDIT.md` §7; earlier text cited
  `KernelA.HH` in error).
