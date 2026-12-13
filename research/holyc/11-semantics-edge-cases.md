# 11 — Language semantics, edge cases, and undocumented behavior

## 11.1 Signedness and width rules

**Verified** (`Doc/HolyC.DD`): "All values are extended to 64-bit when accessed.
Intermediate calculations are done with 64-bit values."

**Verified** (`Doc/GuideLines.DD`): "Use I64 instead of smaller int sizes because the
compiler converts everything to 64-bit. Don't use unsigned unless it actually breaks.
A policy of signed keeps it simple so you don't have to agonize over choices."

**Verified** (`Compiler/CInit.HC` lines ~289–302):
- `>>` (shift right) is arithmetic (sign-extending) for signed types and logical for
  unsigned types.
- `<<` (shift left) is logical.

**Verified** (`Doc/HolyC.DD`): the example:
```
I16 i1;
I32 j1;
j1=i1=0x12345678;		//Resulting i1 is 0x5678 but j1 is 0x12345678

I64 i2=0x8000000000000000;
Print("%X\n",i2>>1);	//Res is 0xC000000000000000 as expected

U64 u3=0x8000000000000000;
Print("%X\n",u3>>1);	//Res is 0x4000000000000000 as expected

I32 i4=0x80000000;		//const is loaded into a 64-bit reg var.
Print("%X\n",i4>>1);	//Res is 0x40000000

I32 i5=-0x80000000;
Print("%X\n",i5>>1);	//Res is 0xFFFFFFFFC0000000
```

## 11.2 Floats

**Verified** (`Doc/HolyC.DD`): "There is no F32 float."
**Verified** (`Compiler/CInit.HC` lines ~3–15): the internal types table lists `F32`/`UF32`
as "Not implemented" / "Fictitious".

**Verified** (`Doc/HolyC.DD`): "To typecast int or F64, use ToI64(), ToBool() or ToF64().
(TempleOS follows normal C float<->int conversion, but sometimes you want to override.
These functions are better than multiplying by "1.0" to convert to float.)"

**Source-derived** (`Compiler/BackLib.HC` lines ~420–430):
- `ICBuiltInFloatConst()` — returns a 2-byte opcode for FLD const or zero.
- Built-in float consts: `pi`, `log2_10`, `log2_e`, `log10_2`, `loge_2`.
- The `OPTf_NO_BUILTIN_CONST` option disables the 10-byte float consts.

## 11.3 `Carry`

**Verified** (`Demo/Carry.HC`):
```
U0 BigCnt()
{
  U64 lo=0,hi=0;
  "BigCnt\n";
  while (hi<0x10) {
    lo+=1<<58;
    hi+=Carry;
    "%016X %016X\n",hi,lo;
  }
}
```

**Corrected attribution (architecture-verification pass, 2026-12-12; see
`AUDIT.md` §7):** an earlier revision cited `Kernel/KernelA.HH` here as
"Verified" — `Carry` does not occur in KernelA.HH. The binding is
`Kernel/KernelB.HH`:251 `public _intern IC_CARRY I64 Carry();` (ZealOS
`KernelB.HH`:204) — an `_intern`-bound builtin; the backend emits
`SETC AL; AND EAX,1` (`OptPass789A.HC`:752–755), and the optimizer fuses
branches on the live carry flag (`OptLib.HC`:260–268, 387–395 →
`IC_BR_CARRY`/`IC_BR_NOT_CARRY`). The semantic claim ("returns the CPU carry
flag") stands; flag adjacency between the producing operation and the read is
an implicit IC-machine contract (the demo's own comment says "Unassemble to
make sure it is right").

## 11.4 `sizeof` and `offset`

**Verified** (`Doc/HolyC.DD`): "Both sizeof() and offset() only accept one level of
member vars."

**Source-derived** (`Compiler/PrsExp.HC` lines ~303–381):
- `sizeof()` accepts multiple levels of member vars (the `while (Lex(cc)=='.')` loop).
- `offset()` accepts multiple levels (the `do { ... } while (Lex(cc)=='.')` loop).

**Discrepancy**: the doc says both accept one level; the source allows multiple levels
for both `sizeof()` and `offset()`.

## 11.5 `no_warn`

**Verified** (`Doc/HolyC.DD`): "A no_warn stmt will suppress an unused var warning."

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsNoWarn()`, lines ~791–805):
- `no_warn var1, var2, ...;` — suppresses the unused-var warning for the listed vars.

## 11.6 `interrupt` / `haserrcode` / `argpop` / `noargpop` / `public`

**Verified** (`Doc/HolyC.DD`): "interrupt, haserrcode, public, argpop or noargpop are
function flags. See IRQKbd()."

**Source-derived** (`Compiler/PrsStmt.HC` lines ~1067–1083):
- `interrupt` — the function is an interrupt handler.
- `haserrcode` — the interrupt handler has an error code pushed on the stack.
- `argpop` — the callee pops the args off the stack.
- `noargpop` — the callee does not pop the args off the stack.
- `public` — the function is public.
- `static` — the function is static.

**Verified** (`Compiler/OptPass789A.HC` lines ~380–420):
```
if (Bt(&cc->htc.fun->flags,Ff_INTERRUPT)) {
  if (Bt(&cc->htc.fun->flags,Ff_HASERRCODE))
    ICAddRSP(tmpi,8);
  ICU16(tmpi,0xCF48);
} else if (cc->htc.fun && cc->htc.fun->arg_cnt &&
      (Bt(&cc->htc.fun->flags,Ff_RET1) ||
       Bt(&cc->htc.fun->flags,Ff_ARGPOP)) &&
      !Bt(&cc->htc.fun->flags,Ff_NOARGPOP)) {
  ICU8(tmpi,0xC2);
  ICU16(tmpi,cc->htc.fun->arg_cnt<<3);
} else
  ICU8(tmpi,0xC3);
```

## 11.7 `lock{}`

**Verified** (`Doc/HolyC.DD`): "lock{} can be used to apply asm LOCK prefixes to code
for safe multicore read-modify-write accesses. The code bracked with have LOCK asm
prefix's applied to relevant insts within. It's a little shoddy."

## 11.8 `static`

**Verified** (`Doc/ScopingLinkage.DD`): "static function vars do not go on the data
heap, no matter the setting of the OPTf_GLBLS_ON_DATA_HEAP. They may in the future."

**Source-derived** (`Compiler/PrsVar.HC` lines ~540–570):
- Static vars can be initialized with a constant expression.
- Static unions are not implemented.

## 11.9 `lastclass`

**Verified** (`Doc/HolyC.DD`): "There is a keyword lastclass you use as a dft arg. It
is set to the class name of the prev arg. See Demo/LastClass.HC, ClassRep(),
DocForm() and Demo/Dsk/BlkDevRep.HC."

**Verified** (`Demo/LastClass.HC`):
```
U0 StructName(U8 *d,U8 *class_name=lastclass)
{
  "%X is a \"%s\".\n",d,class_name;
}
```

## 11.10 `$$`

**Verified** (`Doc/HolyC.DD`): "The '$' is an escape character. Two dollar signs
signify an ordinary $. In asm or HolyC code, it also refers to the inst's address or
the offset in a class definition."

**Source-derived** (`Compiler/Lex.HC` lines ~1100–1130):
- `$$` in a HolyC expression yields the current instruction address (`IC_RIP` in JIT,
  `IC_ABS_ADDR` in AOT).
- `$$` in an asm block yields the asm instruction pointer (`aotc->rip`).
- `$$` in a class definition yields the current member offset.

## 11.11 `interrupt` and the interrupt handler

**Verified** (`Kernel/KInts.HC` lines ~143–160):
```
interrupt U0 IntNop()
{
  OutU8(0xA0,0x20);
  OutU8(0x20,0x20);
  *(dev.uncached_alias+LAPIC_EOI)(U32 *)=0;
}
```

**Verified** (`Kernel/KInts.HC` lines ~143–160): the `interrupt` flag changes the
code generation to use `IRET` (0xCF, preceded by REX.W prefix 0x48 → `IRETQ`) instead of `RET` (0xC3).

## 11.12 Undocumented behaviors

- The `interrupt` flag changes the code generation to use `IRET` instead of `RET`.
- The `haserrcode` flag changes the code generation to pop the error code off the
  stack before `IRET`.
- The `argpop` flag is similar to `Ff_RET1` but is explicit.
- The `noargpop` flag disables the callee-pop.
- The `lock{}` feature is "a little shoddy" — it applies `LOCK` prefixes to
  *relevant* instructions within the block (not every instruction).
- The `lastclass` default argument is set to the class name of the previous argument.
- The `no_warn` statement suppresses the unused-var warning for the listed vars.
- The `static` flag on a function is recognized as `FSF_STATIC` and is applied to the
  function's locals (static local vars).
- The `try`/`catch` mechanism forces all local vars to `noreg` (`cc->flags|=CCF_NO_REG_OPT`).
- The `interrupt` flag is NOT automatically set on try/catch functions — it is set by
  the `interrupt` keyword only.
