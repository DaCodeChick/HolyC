# 07 — Calling conventions

## 7.1 Overview

**Verified** (`Doc/GuideLines.DD`): "No args are passed in regs. RAX holds function
return values, of course."

**Verified** (`Doc/Glossary.DD`): "There is no main() routine. Instead, stmts outside
functions are automatically executed upon loading."

**Source-derived** (`Compiler/PrsExp.HC`, `PrsFunCall()`, lines ~380–600):
- Args are passed on the stack.
- The caller pushes args (in reverse order) and calls the function.
- The callee does **not** pop the args off the stack (unless the function has the
  `argpop` flag or the function has a small enough arg count that `Ff_RET1` is set).
- The return value is in RAX.
- The compiler uses the standard `PUSH RBP / MOV RBP,RSP` frame.

## 7.2 Frame layout

**Verified** (`Doc/GuideLines.DD`):
```
PUSH	RBP
MOV	RBP,RSP
SUB	RSP,nnnn
...
LEAVE
RET
```

**Source-derived** (`Compiler/OptPass789A.HC`, `IC_ENTER`/`IC_LEAVE`, lines ~700–420):
- `IC_ENTER` — pushes the used reg vars (`ICPushRegs`), sets up the frame.
- `IC_LEAVE` — pops the used reg vars (`ICPopRegs`), `LEAVE` or `POP RBP`, and
  `RET` / `RET imm` / `IRET`.

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsFun()`, lines ~140–180):
- The function's arg offsets are `offset += 16` (the RBP+RETURN).
- The function's `size` is the total stack frame size.

## 7.3 Argument passing

**Source-derived** (`Compiler/PrsExp.HC`, `PrsFunCall()`, lines ~380–600):
- Args are pushed onto the stack in reverse order (the first arg is pushed last, so
  it ends up at the highest address).
- The caller then calls the function (`IC_CALL`).
- The `Ff_RET1` flag is set if `0 < arg_cnt << 3 <= I16_MAX` and the function does
  not have `...` — this enables the callee to pop the args (`RET imm`).
- The `argpop` flag enables the callee to pop the args (`RET imm`).
- The `noargpop` flag disables the callee-pop — the caller pops the args via
  `IC_ADD_RSP`.
- When the function has `Ff_RET1` or `Ff_ARGPOP` (and not `Ff_NOARGPOP`), the caller
  emits `IC_ADD_RSP1` (a no-op in the backend) — the callee pops the args via
  `RET imm`. When the function has `Ff_NOARGPOP` (or `Ff_RET1` is not set), the caller
  emits `IC_ADD_RSP` — the caller pops the args.

**Verified** (`Compiler/PrsStmt.HC` lines ~140–180):
```
if (0<tmpf->arg_cnt<<3<=I16_MAX && !Bt(&tmpf->flags,Ff_DOT_DOT_DOT))
  LBts(&tmpf->flags,Ff_RET1);
```

## 7.4 `RET1` / `argpop` / `noargpop`

**Verified** (`Compiler/OptPass789A.HC` lines ~380–420):
```
if (cc->htc.fun && cc->htc.fun->arg_cnt &&
      (Bt(&cc->htc.fun->flags,Ff_RET1) ||
       Bt(&cc->htc.fun->flags,Ff_ARGPOP)) &&
      !Bt(&cc->htc.fun->flags,Ff_NOARGPOP)) {
  ICU8(tmpi,0xC2);
  ICU16(tmpi,cc->htc.fun->arg_cnt<<3);
} else
  ICU8(tmpi,0xC3);
```

**Verified** (`Doc/GuideLines.DD`):
```
"RET1	16	//remove two args"
```

## 7.5 Reg vars

**Verified** (`Doc/HolyC.DD`):
```
U0 Main()
{
  //Only use REGG_LOCAL_VARS or REGG_LOCAL_NON_PTR_VARS for reg vars or else clobbered.
  I64 reg R15 i=5, noreg j=4;
  no_warn i;
  asm {
    MOV	RAX,R15
    CALL	&PUT_HEX_U64
    ...
  }
}
```

**Verified** (`Doc/GuideLines.DD`):
"When interacting with HolyC compiled code, preserve RBP, RSI, RDI, R10-R15 because the
compiler uses these for reg vars. You are free to clobber RAX, RBX, RCX, RDX, R8 and R9.
See Compiler Reg Masks (REGG_LOCAL_VARS), PUSH_C_REGS and POP_C_REGS."

**Verified** (`Kernel/KernelA.HH` lines ~1801–1805):
```
#define REGG_CLOBBERED		0x013F //RAX,RCX,RDX,RBX,R8
#define REGG_SAVED		0x0030 //RBP,RSP
#define REGG_STK_TMP		0x0200 //R9
#define REGG_LOCAL_VARS		0xCCC0 //RSI,RDI,R10,R11,R14,R15
#define REGG_LOCAL_NON_PTR_VARS	0x3000 //R12,R13
```

**Verified** (`Doc/GuideLines.DD`):
"An unused gap on the stk is left for reg vars."

## 7.6 `interrupt` / `haserrcode`

**Verified** (`Doc/HolyC.DD`): "interrupt, haserrcode, public, argpop or noargpop are
function flags. See IRQKbd()."

**Source-derived** (`Compiler/OptPass789A.HC` lines ~380–420):
- `interrupt` — the function uses `IRET` (0xCF, preceded by REX.W prefix 0x48 →
  `IRETQ` in 64-bit mode) instead of `RET`.
- `haserrcode` — the function pops 8 bytes off the stack before `IRET` (the error
  code).

**Verified** (`Kernel/KInts.HC` lines ~143–160):
```
interrupt U0 IntNop()
{
  OutU8(0xA0,0x20);
  OutU8(0x20,0x20);
  *(dev.uncached_alias+LAPIC_EOI)(U32 *)=0;
}
```

## 7.7 `Call()` and `LastFun`

**Verified** (`Kernel/KernelB.HH` lines ~44–48):
- `Call(U8 *machine_code)` — calls a function by its machine-code address. Implemented
  as an asm function (`_CALL`).
- `CallExtStr(U8 *name, ...)` — searches the sym table for a function by name and calls
  it with the given args.
- `CallInd(I64 (*fp_addr)(...), ...)` — calls a function pointer with the given args.
- `CallExtNum(I64 num, ...)` — calls an external function by its number.
- `LastFun(I64 argc, I64 *argv)` — executes the last function defined (used by
  `ExeFile()`/`RunFile`).

**Verified** (`Doc/HolyC.DD`): "When dealing with function addresses such as for
callbacks, precede the name with '&'."

## 7.8 `call` with no args

**Verified** (`Doc/HolyC.DD`): "Function with no args, or just default args can be
called without parentheses."
```
Dir("*");
Dir();
Dir;
```

## 7.9 `SysTry` / `SysUntry`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsTryBlk()`, lines ~830–880):
- `try { ... } catch { ... }` — the try block is wrapped with a `SysTry()` call that
  pushes an exception handler onto the task's exception stack.
- The catch block is called if the try block throws.

## 7.10 JIT vs AOT calling

**Source-derived** (`Compiler/PrsExp.HC`, `PrsFunCall()`, lines ~545–600):
- In JIT mode, direct calls use `IC_CALL` (a relative call).
- In AOT mode, direct calls use `IC_CALL_IMPORT` (if the function is an import) or
  `IC_CALL_EXTERN` (if the function is extern) or `IC_CALL` (if the function is local).
- Indirect calls (function pointers) use `IC_CALL_INDIRECT`.
- Indirect calls to externs use `IC_CALL_INDIRECT2`.

## 7.11 Undocumented behaviors

- The `Ff_RET1` flag is set when `0 < arg_cnt << 3 <= I16_MAX` and the function does
  not have `...`. This is an optimization that allows the callee to pop the args
  (`RET imm`).
- The `argpop` flag is similar to `Ff_RET1` but is explicit.
- The `noargpop` flag disables the callee-pop.
- The `interrupt` flag changes the code generation to use `IRET` instead of `RET`.
- The `haserrcode` flag changes the code generation to pop the error code off the
  stack before `IRET`.
