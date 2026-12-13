# 06 — Functions, scoping, linkage, and calling conventions

## 6.1 Function declarations and definitions

**Verified** (`Doc/HolyC.DD`): "There is no main() function. Any code outside of
functions gets executed upon start-up, in order."

**Verified** (`Doc/Glossary.DD`): "There is no main() routine. Instead, stmts outside
functions are automatically executed upon loading."

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsFunJoin()`, lines ~80–140):
- A function declaration/definition has the form:
  ```
  [public] [interrupt] [haserrcode] [argpop] [noargpop] [static] [asm]
  ReturnType Name(args...) { ... }
  ```
- The return type can be a class, an internal type, or a pointer type.
- `public` marks the function as public (`HTF_PUBLIC`).
- `static` marks the function as static (function-scope).
- `asm` marks the function as an asm-defined function (see §6.2).
- `interrupt`, `haserrcode`, `argpop`, `noargpop` are function flags.

**Verified** (`Doc/HolyC.DD`): "`interrupt`, `haserrcode`, `public`, `argpop` or
`noargpop` are function flags. See IRQKbd()."

## 6.2 Function flags

**Source-derived** (`Compiler/CompilerA.HH` lines ~363–366; `Compiler/PrsStmt.HC`
lines ~1067–1083):

| Flag | Meaning |
|------|---------|
| `interrupt` | The function is an interrupt handler. Code generation uses `IRET` (0xCF) instead of `RET` (0xC3). |
| `haserrcode` | The interrupt handler has an error code pushed on the stack (popped via `ICAddRSP(tmpi,8)` before `IRET`). |
| `argpop` | The callee pops the args off the stack (`RET imm`, `0xC2`). |
| `noargpop` | The callee does not pop the args off the stack (overrides `argpop`). |
| `public` | The function is public (`HTF_PUBLIC`). |
| `static` | The function is static (function-scope). |

**Verified** (`Compiler/OptPass789A.HC` lines ~380–420):
```
if (Bt(&cc->htc.fun->flags,Ff_INTERRUPT)) {
  if (Bt(&cc->htc.fun->flags,Ff_HASERRCODE))
    ICAddRSP(tmpi,8);
  ICU16(tmpi,0xCF48);
} else if (... Ff_RET1 || Ff_ARGPOP) {
  ICU8(tmpi,0xC2);
  ICU16(tmpi,arg_cnt<<3);
} else
  ICU8(tmpi,0xC3);
```

**Verified** (`Doc/HolyC.DD`): "Only use REGG_LOCAL_VARS or REGG_LOCAL_NON_PTR_VARS
for reg vars or else clobbered."

## 6.3 Default arguments

**Verified** (`Doc/HolyC.DD`):
"Function with no args, or just default args can be called without parentheses."
```
Dir("*");
Dir();
Dir;
```

**Verified** (`Doc/HolyC.DD`): "Default args don't have to be on the end. This code is
valid:"
```
U0 Test(I64 i=4,I64 j,I64 k=5)
{
  Print("%X %X %X\n",i,j,k);
}

Test(,3);
```

**Source-derived** (`Compiler/PrsVar.HC` lines ~625–645):
- Default arguments can be specified with `=expr`.
- The default value is a compile-time constant expression (compiled to machine code
  and called via `Call(machine_code)`).
- The default value can be a string (`MLF_STR_DFT_AVAILABLE` flag).
- `lastclass` is a special default argument that is set to the class name of the
  previous argument.

## 6.4 Variadic functions

**Verified** (`Doc/HolyC.DD`):
"Variable arg count functions (`...`) can access their args with built-in variables
similar to 'this' in C++. They are 'I64 argc' and 'I64 argv[]'."
```
I64 AddNums(...)
{
  I64 i,res=0;
  for (i=0;i<argc;i++)
    res+=argv[i];
  return res;
}

AddNums(1,2,3);
ans=6
```

**Source-derived** (`Compiler/PrsVar.HC`, `PrsDotDotDot()`, lines ~373–410):
- `...` is a special argument marker.
- It is followed by two built-in members: `argc` (an `I64`) and `argv` (an array of
  `I64`s, with `dim.cnt=127` arbitrary).
- The `...` flag is `Ff_DOT_DOT_DOT` and `MLF_DOT_DOT_DOT`.

## 6.5 `static`

**Source-derived** (`Compiler/PrsVar.HC` lines ~540–570):
- `static` function vars do not go on the data heap (regardless of
  `OPTf_GLBLS_ON_DATA_HEAP`).
- Static vars can be initialized with a constant expression.
- Static unions are not implemented.

## 6.6 `public`

**Source-derived** (`Compiler/PrsStmt.HC` lines ~1083–1088):
- `public` marks the function as public (`HTF_PUBLIC`).
- Public functions are exported from AOT modules (see §6.10).

## 6.7 `extern` / `import` / `_extern` / `_import`

**Verified** (`Doc/ScopingLinkage.DD`):
- `extern` binds a new `HTT_FUN` or `HTT_GLBL_VAR` sym to an existing sym of the same
  name if it exists in the sym table (just-in-time code). It also can be used to
  generate a forward reference.
- `import` binds a new sym to a sym of the same name imported from the task's sym
  table at `Load()` time. If no sym exists to bind to at `Load()` time, the code
  using this sym will be left incomplete until the sym is defined.
- `_extern` binds a new sym to an existing sym of a **different** name. It must exist
  in the sym table. Basically, this binds C to asm.
- `_import` binds a new sym to a sym of a **different** name imported from the task's
  sym table at `Load()` time. If no sym exists to bind to at `Load()` time, the code
  using this sym will be left incomplete until the sym is defined. Basically, this
  binds C to asm from elsewhere.

**Verified** (`Doc/ScopingLinkage.DD`, AOT table):
```
asm export label::   G C S MG   N
asm        label:   G C   MG   N
asm local  @@label: G C   AL   N
asm IMPORT label;   G C   MR   N
asm export label::   F C S BG   N
asm        label:   F C   BG   N
asm local  @@label: F C   AL   N
asm IMPORT label;   F C   BR   N
C   goto   label:   F C   FG   N

#define  x     MR   D
function G C S MR   D
var      F R   FR   N
var      F S   FR   N
static   var      F C   FR D N
var      G C S MR D D
var      G D   MR N D
class    G     MR   D
class    member   G     MR   P
extern   class    G     MR   D
extern   function G C   MR   W
import   function G C   MR   D
import   var      G C   MR   D
_extern  function G C   MR   D
_extern  var      G C   MR   D
_import  function G C   MR   D
_import  var      G C   MR   D
```

**Verified** (`Doc/ScopingLinkage.DD`, JIT table):
```
asm export label::   G C S Tg   N
asm        label:   G C   BG   N
asm local  @@label: G C   AL   N
asm IMPORT label;   G C   TR   N
asm export label::   F C   BG   N
asm        label:   F C   BG   N
asm local  @@label: F C   AL   N
asm IMPORT label;   F C   BR   N
C   goto   label:   F C   FG   N

#define  x   D TR   D
function G C F TR   D
var      F R   FR   N
var      F S   FR   N
static   var      F C   FR D N
var      G C G TR D D
var      G D G TR S D
class    G   C TR   D
class    member   G     TR   P
extern   class    G   C TR   D
extern   function G C F TR   W
extern   var      G C G TR   D
extern   var      G D G TR   D
_extern  function G C F TR   D
_extern  var      G C G TR   D
```

## 6.8 `_intern`

**Source-derived** (`Compiler/PrsStmt.HC` lines ~1055–1065):
- `_intern` binds a function to a built-in (internal) function with a specific opcode.
- The `_intern` directive is used to define a built-in function (e.g. for the
  internal types and operations).

## 6.9 `static` vars in functions

**Verified** (`Doc/ScopingLinkage.DD`): "Note: static function vars do not go on the
data heap, no matter the setting of the OPTf_GLBLS_ON_DATA_HEAP. They may in the
future."

## 6.10 Scoping rules

**Verified** (`Doc/ScopingLinkage.DD`):
- JIT uses the current task's hash sym table and its parent tasks' tables. Syms are
  fetched from parent tasks' tables if not found locally in the current task's table.
- When a sym is placed into a table, older syms with identical names will be
  overshadowed if they exist.
- Duplicates are not allowed in many cases (especially in asm blocks), but are
  allowed by design in other cases (so you can repeatedly `#include` the same file
  from the cmd line while developing it).
- All offspring tasks of a task inherit syms.

**Verified** (`Doc/GuideLines.DD`):
"Hash Sym Tables — Basically, syms are placed into hash tables and child process hash
tables are chained to parents. This provides scopes for vars and functions."

## 6.11 Linkage

**Source-derived** (`Compiler/CMain.HC`, `CmpJoin()`, lines ~40–90):
- In JIT mode, the compiler allocates a new hash table for the function's locals and
  glbls. The glbl hash table is chained to the parent's table (`Fs->hash_table`).
- In AOT mode, the glbl hash table is chained to the `cmp.asm_hash` (for the first
  level) or to the parent's table.
- In AOT mode, `import` functions are left incomplete until the sym is defined
  (the `IET_IMPORT` type is used in the patch table).

## 6.12 `_extern` / `_import`

**Verified** (`Doc/ScopingLinkage.DD`):
- `_extern` binds a C function to an asm label with a different name.
- `_import` binds a C function to an asm label imported from another module.
- These must start with an underscore (`_`) to be recognized as asm-callable
  functions.

## 6.13 `reg` / `noreg`

**Verified** (`Doc/HolyC.DD`): "reg or noreg can be placed before a function local var
name. You can, optionally, specify a reg after the reg keyword."
```
U0 Main()
{
  I64 reg R15 i=5, noreg j=4;
  ...
}
```

**Verified** (`Doc/ScopingLinkage.DD`): "Local non-reg function vars can be accessed
in asm blks with &i[RBP] for example."

## 6.14 `no_warn`

**Verified** (`Doc/HolyC.DD`): "A no_warn stmt will suppress an unused var warning."

## 6.15 `static` function vars

**Verified** (`Doc/ScopingLinkage.DD`): "static function vars do not go on the data
heap, no matter the setting of the OPTf_GLBLS_ON_DATA_HEAP. They may in the future."

## 6.16 `public` and AOT export

**Verified** (`Compiler/CMain.HC` lines ~480–490):
- In AOT mode, `public` functions are exported from the `.BIN` module via the patch
  table (`IET_REL32_EXPORT`, `IET_IMM32_EXPORT`, etc.).

## 6.17 Undocumented behaviors

- The `static` flag on a function (not just a var) is recognized as `FSF_STATIC`
  and is applied to the function's locals (static local vars).
- `interrupt` is a function flag that changes the code generation to use `IRET`
  instead of `RET`.
- `haserrcode` is a function flag that changes the code generation to pop the error
  code off the stack before `IRET`.
- `argpop` and `noargpop` control whether the callee pops the args off the stack.
- The `lastclass` default argument is set to the class name of the previous argument
  (and is used by `ClassRep`, `DocForm`, etc.).
