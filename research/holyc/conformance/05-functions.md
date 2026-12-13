# HC-FUN — Functions, Scoping, Linkage Conformance

Source of truth: `Compiler/PrsVar.HC` (declarations), `Compiler/PrsStmt.HC`
(function statements), `Compiler/PrsLib.HC` (`PrsFunJoin`, resolution),
`Doc/ScopingLinkage.DD`, `Doc/HolyC.DD`. All Source-derived (revision `c26482b`).

## 1. Function definition

- **HC-FUN-01.** Syntax: `Type Name(args) [flags] { stmts }`. There is **no
  `main()` requirement** — the entry point is declared with `IET_MAIN` via the
  `.PRJ`/boot mechanism, not a language keyword.
- **HC-FUN-02.** Parameter list: typed declarators, separated by `,`. Arrays are
  not allowed in parameter lists: `"No arrays in fun args at "`
  (`Compiler/PrsVar.HC`:257). Pointer parameters are the norm.
- **HC-FUN-03.** Default arguments are supported: a parameter may carry a default
  value expression; call sites omit trailing defaulted args. `lastclass` is a
  default-arg keyword bound to the previous arg's class name
  (`Compiler/PrsVar.HC`:631; `Demo/LastClass.HC`).
- **HC-FUN-04.** Functions may be recursive (name is in scope inside the body).
  There is no separate prototype requirement; a call to a not-yet-defined
  function at global scope follows the forward-reference rules (`"Illegal fwd ref
  at "`, `Compiler/PrsExp.HC`:839).

## 2. Function flags (declaration-level)

- **HC-FUN-05.** `interrupt` — the function is an interrupt handler; codegen emits
  `REX.W IRET` (`ICU16(tmpi,0xCF48)` = 0x48 0xCF, `Compiler/PrsStmt.HC`:1070–1072)
  and sets `FSF_NOARGPOP` in the same statement. **x86-64-specific.**
- **HC-FUN-06.** `argpop` / `noargpop` — callee-pops / caller-pops argument stack.
  `argpop`: the callee removes its args via `RET imm16` (`RET1` opcode 0xC2 +
  IMM16, `Compiler/OpCodes.DD`); the caller's `IC_ADD_RSP1` is a backend no-op
  (`Compiler/OptPass789A.HC`:1038). `noargpop`: the caller emits `IC_ADD_RSP` →
  `ICAddRSP()` (`Compiler/BackLib.HC`:59). Default (neither flag): caller pops via
  `IC_ADD_RSP` unless the function qualifies for `RET1` (0 args or small frame —
  `Ff_RET1` set when `0 < arg_cnt<<3 <= I16_MAX` and no varargs).
- **HC-FUN-07.** `haserrcode` — interrupt-style error code handling (pairs with
  `interrupt`); part of `FSG_FUN_FLAGS1`
  (`Compiler/CompilerA.HH`:365–367).
- **HC-FUN-08.** `noreg` / no-register optimization: a function containing
  try/catch compiles all locals as memory vars (`CCF_NO_REG_OPT`,
  `Compiler/PrsStmt.HC` ~852 — source TODO, undocumented). A conforming
  implementation may optimize registers there; observable behavior is unchanged.

## 3. Scoping

- **HC-FUN-09.** Scopes are lexical blocks; a name declared in an inner block
  shadows outer declarations. Function-local variables live in the stack frame
  (`reg_offsets` / `IC_ENTER`/`IC_LEAVE` frame setup).
- **HC-FUN-10.** Global scope: file-scope declarations are globals for the whole
  compilation unit chain (`#include` flattens into one scope chain via the lex
  include stack).
- **HC-FUN-11.** Class members are scoped to the class; member lookup uses
  `MemberFind()` which searches the class's member list (and base class chain,
  one base max — HC-TYP-08).

## 4. Linkage

- **HC-FUN-12.** Default linkage is internal-to-module for functions unless
  exported: AOT modules export via the patch table (`IET_REL32_EXPORT` etc.,
  `Compiler/CMain.HC` ~493–512) and the hash table (`HTT_EXPORT_SYS_SYM`).
- **HC-FUN-13.** `extern` — declare an external symbol. **Each symbol may be
  extern'd only once** (`Doc/Quirks.DD`); redeclaration raises `"Redefinition at "`
  region checks (`Compiler/PrsVar.HC`). `_extern` binds a HolyC name to a
  different asm symbol name (HC-STM-19a).
- **HC-FUN-14.** `import` — AOT-mode-only forward import of a not-yet-present
  symbol; raises `"import not needed at "` in JIT mode (`Compiler/PrsStmt.HC`:270)
  and `"attempt to define import at "` if later defined.
- **HC-FUN-15.** Kernel/system symbols are referenced as `$$Fs->name` style paths
  resolved through `Fs->hash_table` (`Doc/HolyC.DD`:222; `Compiler/Lex.HC`
  dollar-symbol handling). This is a **runtime dependency**: `$$Fs`/`$$Gs` require
  the TempleOS kernel's hash tables to exist.

## 5. Calls

- **HC-FUN-16.** Call syntax `f(a,b,...)`. Argument conversion is **not
  type-checked**: values are passed as 64-bit words; the callee interprets per its
  declared parameter types only where codegen requires (register/stack placement
  is uniform 8-byte slots in the reference).
- **HC-FUN-17.** Variadic: HolyC has no user-defined varargs in the C sense;
  `Print`/`StrPrint`-style variadics are implemented as kernel functions with
  fixed leading args plus a vararg tail (see `Kernel/StrPrint.HC`). The
  `"..."` token appears in this context only.
- **HC-FUN-18.** Function pointer type: `Type (*fp)(args)` — the reference parses
  pointer-to-function declarators with the `(*name)` form
  (`Demo/ClassMeta.HC`:35 `U0 (* fp_output_fun)(I64 i);`).
- **HC-FUN-19.** Indirect calls: `(*fp)(args)` or `fp(args)` where `fp` is a
  function pointer; codegen uses `IC_CALL_INDIRECT`/`IC_CALL_INDIRECT2` with an
  extra 8-byte arg-pop fixup (`Compiler/PrsExp.HC`:574–582).

## 6. Return

- **HC-FUN-20.** `return expr;` inside a function; `"Not in fun.  Can't return a
  val "` outside (:1091). Return value lands in `RAX` (x86-64). A function with no
  return value is declared with a `U0`-family return type.
- **HC-FUN-21.** Falling off the end of a value-returning function yields
  undefined value (no diagnostic in the reference).