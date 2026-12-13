# HC-TYP — Type System Conformance

Source of truth: `Compiler/CInit.HC` (`internal_types_table` ~1–17, raw-type
defines), `Kernel/KernelA.HH` (`RT_*` ~1564–1579), `Compiler/PrsVar.HC`,
`Compiler/PrsExp.HC` (`PrsSizeOf`/`PrsOffsetOf` ~303–381).
All Source-derived (revision `c26482b`).

## 1. Built-in scalar types

- **HC-TYP-01.** The internal type table (`internal_types_table`,
  `Compiler/CInit.HC`:1–17) contains exactly 17 entries:
  `I0i, I0, U0i, U0, I8i, I8, Bool, U8i, U8, I16i, U16i, I32i, U32i, I64i, U64i,
  F64i, F64`. The `*i` variants are the "internal" (bit-packed/signed-overflow?)
  forms used by the hash table; user-visible declarations use the plain forms.
- **HC-TYP-02.** Type widths (architecture-**independent** language facts of the
  reference): `I8/U8` = 1 byte, `I16/U16` = 2, `I32/U32` = 4, `I64/U64` = 8,
  `F64` = 8, pointer = 8. `I0/U0` are zero-width member types (size 0, used for
  bit-level tricks); `Bool` is 1 byte.
- **HC-TYP-03.** There is no 32-bit float. `RT_F32` (12) and `RT_UF32` (13) are
  marked `//Not implemented` / `//Not implemented, Fictitious`
  (`Kernel/KernelA.HH`:1575–1576); `RT_UF64` (15) is `//Fictitious` (:1578);
  `Doc/HolyC.DD`:18–19 confirms "double / no F32 float". **A conforming frontend
  must reject `F32`/`UF32`/`UF64` as type names** (they are not in
  `internal_types_table`, so `PrsVar` raises `"Expecting type at "`).
- **HC-TYP-04.** Integer type names are case-sensitive exact spellings:
  `I64`, `U64`, `I32`, … (uppercase `I`/`U` + digits). No `int`, `long`, `short`,
  `char`, `float`, `double` aliases exist in the internal type table. (`bool`? —
  `Bool` is the table entry; there is no lowercase alias in
  `internal_types_table`.)
- **HC-TYP-05.** The `U64i`/`I64i` classes are unions of `u64`/`f64` and
  `u64`/`i64` (`Kernel/KernelA.HH`:95, 105) — kernel-internal, exposed to allow
  bit-level re-interpretation of scalars via member access (`.u64`, `.f64`, `.i64`,
  `.u8[..]`, etc.). This is how `Demo/SubIntAccess.HC` does sub-integer access.

## 2. Pointer types

- **HC-TYP-06.** Pointer type syntax: `Type *name` and `Type*name` (the `*` binds
  to the declarator; `PrsVar` accepts multiple `*` levels — more than a small
  limit raises `"Too many *'s at "` `Compiler/PrsVar.HC`:307, 328). Pointer size
  equals `RT_PTR` = `RT_I64` = 8 bytes (`Kernel/KernelA.HH` `RT_*` block).
- **HC-TYP-07.** `sizeof(x*)` — a `sizeof` operand ending in `*` yields pointer
  size regardless of the pointee (`Compiler/PrsExp.HC` ~349–352:
  `if (cc->token=='*') { while (Lex(cc)=='*'); i=sizeof(U8 *); }`).

## 3. Classes

- **HC-TYP-08.** `class Name { members };` — members are typed declarations; at
  most **one base class** is allowed: a second `class Base2 : Base1` form raises
  `"Only one base class allowed at this time at "` (`Compiler/PrsStmt.HC`:49).
  Base-class syntax is `class Child : Parent`.
- **HC-TYP-09.** Class layout is **packed**: no alignment padding is inserted
  between members; each member's offset is the running sum of prior member sizes
  (`MemberFind`/`tmpm->offset` accumulation in `PrsOffsetOf`,
  `Compiler/PrsExp.HC` ~355–381). This is architecture-independent.
- **HC-TYP-10.** `sizeof(Type)` and `sizeof(var)` are compile-time constants of
  type `I64` (`ICAdd(cc,IC_IMM_I64,i,cmp.internal_types[RT_I64])`,
  `Compiler/PrsExp.HC` ~350, 380).
- **HC-TYP-11.** `sizeof`/`offset` accept **multiple levels** of member access:
  `sizeof(class.member.submember)` and `offset(class.a.b.c)` are accepted by the
  `while (Lex(cc)=='.')` / `do {...} while (Lex(cc)=='.')` loops
  (`Compiler/PrsExp.HC` ~331–345, ~371–378). **Doc discrepancy:** `Doc/HolyC.DD`:232
  claims only one level is supported. The source is authoritative for reference
  behavior; a conforming implementation must document which it follows.
- **HC-TYP-12.** `sizeof` of a class *instance expression* multiplies by array
  dimension: `i=tmpc->size*tmpm->dim.total_cnt` (`Compiler/PrsExp.HC` ~313, 344) —
  `sizeof(arr)` where `arr` is a local array covers the whole array.
- **HC-TYP-13.** `sizeof` of a function symbol yields its body size from debug
  info (`Compiler/PrsExp.HC` ~322–327); if no debug info: `"Size not defined at "`
  (:323).
- **HC-TYP-14.** `offset(class.member)` yields the member's byte offset in the
  class; requires at least one `.` — otherwise `"Expecting '.' at "`
  (`Compiler/PrsExp.HC`:370). Unknown member: `"Invalid member at "` (:374).
- **HC-TYP-15.** Class member metadata: members may carry `format "..."` and
  `data` metadata clauses parsed at class-member level
  (`Doc/HolyC.DD` ~225; `Demo/ClassMeta.HC`). Metadata is reflective data, not
  code.
- **HC-TYP-16.** `lastclass` is a default-argument keyword bound to the class name
  of the previous argument (`Doc/HolyC.DD` ~227; `KW_LASTCLASS`→`MLF_LASTCLASS`,
  `Compiler/PrsVar.HC`:631; `Demo/LastClass.HC`).

## 4. Unions

- **HC-TYP-17.** `union Name { members };` overlays members at offset 0. Static
  unions are **not implemented**: `"Static unions are not implemented "`
  (`Compiler/PrsVar.HC`:541).
- **HC-TYP-18.** `$$=expr` sets the offset/alignment of the next member or class
  (the `$`-offset operator; `Compiler/PrsVar.HC` ~425–445 with `class_dol_offset`,
  `neg_offset`; the class size accumulates `tmpc->size+=tmpc->neg_offset`,
  `Compiler/PrsStmt.HC`:57). This is the only way to override packed layout.

## 5. Arrays

- **HC-TYP-19.** Array declarators use `[dim]` on the member/variable; dimension
  must be a compile-time constant; invalid size raises `"Invalid array size at "`
  (`Compiler/PrsVar.HC`:263). **Arrays are not allowed in function arguments** —
  `"No arrays in fun args at "` (`Compiler/PrsVar.HC`:257); pointer parameters are
  the conforming alternative.
- **HC-TYP-20.** `Dim()`/dimension access and `[]` indexing follow the array's
  total dimension count (`tmpm->dim.total_cnt`).

## 6. Function and class types as values

- **HC-TYP-21.** Function symbols are hash entries of type `HTT_FUN`; taking a
  function's address for an `extern` function raises `"Can't take addr of extern
  fun"` (`Compiler/PrsExp.HC`:636). `&FunName` on a locally-defined function is
  the address-of-function form.
- **HC-TYP-22.** Type casting is **postfix**: `expr(Type)` — confirmed by usage
  `MemberMetaData("percentile",ml)(F64)` (`Demo/ClassMeta.HC`:58) and
  `Call(machine_code)(F64)` (`Demo/CompileDemo.HC`:16), and by
  `Doc/HolyC.DD`:57 "Type casting is postfix. To typecast int or F64, use
  ToI64(), ToBool() or ToF64()." The C prefix form `(I64)x` at expression start
  raises `"Use TempleOS postfix typecasting at "` when the parenthesized token is a
  class/internal type name (`Compiler/PrsExp.HC` ~728–731). Note the doc also
  recommends the library functions `ToI64`/`ToBool`/`ToF64` for float↔int
  conversion ("TempleOS follows normal C float<-->int conversion, but sometimes you
  want to override").

## 7. Void / no-value

- **HC-TYP-23.** The no-value return type is spelled `U0` (used as
  `U0 FunName()` in every demo). There is no `void` keyword in the internal type
  table.
