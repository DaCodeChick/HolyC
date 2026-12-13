# 03 — Type system, classes, and memory layout

## 3.1 Built-in types

**Verified** (`Compiler/CInit.HC`, lines ~3–15; `Doc/HolyC.DD`):

| HolyC type | Alias | Bytes | Signedness |
|-----------|-------|-------|-----------|
| `U0` | `void` (zero-size) | 0 | — |
| `U0i` | internal zero-size | 0 | — |
| `I0` | (zero-size) | 0 | — |
| `I8` | `char` | 1 | signed |
| `U8` | `unsigned char` | 1 | unsigned |
| `I8i` | internal 1-byte int | 1 | signed |
| `Bool` | internal 1-byte int | 1 | signed |
| `I16` | `short` | 2 | signed |
| `U16` | `unsigned short` | 2 | unsigned |
| `I32` | `int` | 4 | signed |
| `U32` | `unsigned int` | 4 | unsigned |
| `I64` | `long` (64-bit) | 8 | signed |
| `U64` | `unsigned long` (64-bit) | 8 | unsigned |
| `F64` | `double` | 8 | signed float |
| `RT_PTR` | pointer | 8 | signed (signed to allow negative err codes) |

**Verified** (`Compiler/CInit.HC` lines ~3–15): internal types list `I8i`, `I16i`, `U16i`,
`I32i`, `U32i`, `I64i`, `U64i`, `F64i` — these are the `i`-suffixed variants that expose
sub-word access (e.g. `I64i` union allows `.u16[1]` access).

**Verified** (`Doc/HolyC.DD`): "There is no F32 float."

**Verified** (`Kernel/KernelA.HH` lines ~1564–1578): the internal type codes
include `RT_F32` (12, "Not implemented"), `RT_UF32` (13, "Not implemented, Fictitious"),
and `RT_UF64` (15, "Fictitious"). These are NOT in the `internal_types_table`
(`Compiler/CInit.HC` lines ~6–15) — the table only lists `I0i`, `I0`, `U0i`, `U0`, `I8i`,
`I8`, `Bool`, `U8i`, `U8`, `I16i`, `U16i`, `I32i`, `U32i`, `I64i`, `U64i`, `F64i`, `F64`
(17 entries). The `F32`/`UF32`/`UF64` codes appear in the `ST_RAW_TYPES` display string
(`Compiler/CInit.HC` line ~208) and in the raw-type defines. `RT_PTR` is numerically
equal to `RT_I64` (=10) but treated as a pointer type.

**Verified** (`Compiler/CInit.HC` line ~3):
```
class CInternalType
{
  U8 type,size,name[8];
} internal_types_table[INTERNAL_TYPES_NUM]={
  {RT_I0,0,"I0i"},{RT_I0,0,"I0"},{RT_U0,0,"U0i"},{RT_U0,0,"U0"},
  {RT_I8,1,"I8i"},{RT_I8,1,"I8"},{RT_I8,1,"Bool"},
  {RT_U8,1,"U8i"},{RT_U8,1,"U8"},
  {RT_I16,2,"I16i"},{RT_U16,2,"U16i"},
  {RT_I32,4,"I32i"},{RT_U32,4,"U32i"},
  {RT_I64,8,"I64i"},{RT_U64,8,"U64i"},
  {RT_F64,8,"F64i"},{RT_F64,8,"F64"},
};
```

## 3.2 Signedness rules

**Source-derived** (`Compiler/PrsVar.HC`, `PrsType()`):
- No type-checking: any expression can be assigned to any type; the value is truncated
  or sign-extended to fit the destination.
- Signed integer literals are loaded as 64-bit constants; assigning a signed value to a
  smaller type truncates it (with sign extension into the 64-bit intermediate).
- All values are extended to 64-bit when accessed. Intermediate calculations are done
  with 64-bit values (`Doc/HolyC.DD`).

**Verified** (`Doc/HolyC.DD`):
```
U0 Main()
{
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
}
```

**Verified** (`Compiler/CInit.HC` lines ~289–302):
- `>>` (shift right) is **arithmetic** (sign-extending) for signed types and logical
  for unsigned types. This is confirmed by the `I64` example in the doc.
- `<<` (shift left) is logical.

## 3.3 Classes

### 3.3.1 Syntax

**Verified** (`Compiler/PrsStmt.HC`, `PrsClass()`, lines ~1–66):
```
[public] class Name [:BaseClass] {
  ... members ...
};
```
- `public` marks the class as public (`HTF_PUBLIC`).
- A class may have **one** base class (`: BaseClass`). Multiple bases are rejected with
  `LexExcept("Only one base class allowed at this time at ")`.
- The class is stored in the hash table with `HTT_CLASS` type and `Cf_EXTERN` flag set
  initially (`Cf_EXTERN` is cleared when the class is actually defined).
- `extern class Name;` is a forward reference — only pointer references to the class
  are allowed (`Doc/Quirks.DD`).

### 3.3.2 Memory layout

**Source-derived** (`Compiler/PrsVar.HC`, `PrsVarLst()`, lines ~415–700):

For a class (non-union), each member is placed at `tmpm->offset = tmpc->size`, and
`tmpc->size += member_size * dim.total_cnt`. There is **no alignment padding**: classes
are **packed**, not aligned. The only exceptions are:
- `$$=expr;` — explicit offset, which can move a member to an explicit position
  (and can move it backward, via `neg_offset`).
- `union` — members are placed at the same offset (the union base) and the class size
  is the maximum of all members.

**Verified** (`Compiler/PrsVar.HC` lines ~660–670):
```
case PRS1B_CLASS:
  if (mode&PRSF_UNION) {
    tmpm->offset=union_base;
    if (tmpc->size-union_base<i)
      tmpc->size=i+union_base;
  } else {
    tmpm->offset=tmpc->size;
    tmpc->size+=i;
  }
```

**Verified** (`Compiler/PrsVar.HC` lines ~430–460): the `$$=` operator:
```
while (cc->token=='$$') {
  if (Lex(cc)!='=') LexExcept(cc,"Expecting '=' at ");
  Lex(cc); //skip =
  cc->class_dol_offset=LexExpression(cc);
  if (-cc->class_dol_offset>tmpc->neg_offset)
    tmpc->neg_offset=-cc->class_dol_offset;
  if (mode&PRSF_UNION)
    union_base=cc->class_dol_offset;
  else
    tmpc->size=cc->class_dol_offset;
  if (cc->token!=';') LexExcept(cc,"Missing ';' at");
  Lex(cc); //skip ;
}
```

**Verified** (`Doc/HolyC.DD`): "A class can be accessed as a whole are subints, if you
put a type in front of the class declaration." Example:
```
public I64i union I64
{
  I8i i8[8];
  U8i u8[8];
  I16 i16[4];
  U16 u16[4];
  I32 i32[2];
  U32 u32[2];
};
I64 i=0x123456780000DEF0;
i.u16[1]=0x9ABC;
```

### 3.3.3 Unions

**Verified** (`Compiler/PrsVar.HC` lines ~415–420; `Doc/HolyC.DD`):
- `union` is like a class but members share the same offset (the union base).
- The union size is the maximum of all member sizes.
- `union` is **not** preceded by a `union` label after definition — it's a class that
  happens to be a union.
- Some common unions are declared in `KernelA.HH` for 1, 2, 4, and 8 byte objects
  (e.g. `I64i`, `U64i`, `I32i`, `U32i`, `I16i`, `U16i`, `I8i`, `U8i`).

### 3.3.4 Arrays

**Source-derived** (`Compiler/PrsVar.HC`, `PrsArrayDims()`):
- Array dimensions are declared with `[N]`.
- The total size is `element_size * total_cnt`.
- Array size can be a constant expression or an undefined array size (for
  static/dynamic vars).

### 3.3.5 `sizeof` and `offset`

**Verified** (`Compiler/PrsExp.HC`, lines ~303–381):
- `sizeof(classname)` — size of the class in bytes.
- `sizeof(classname.member)` — size of the member (or array of members).
- `sizeof(classname.member.submember)` — the `while (Lex(cc)=='.')` loop in
  `PrsSizeOf()` allows multiple levels of member access (the doc says only one level
  is supported). Verified in `Compiler/PrsExp.HC` lines ~315–360 (the `pu_sizeof_member:`
  label is reached via `while (Lex(cc)=='.')`).
- `sizeof(fun_ptr)` — `sizeof(U8 *)` = 8.
- `offset(classname.member)` — offset of the member in the class.
- `offset()` accepts multiple levels (`do { ... } while (Lex(cc)=='.')`) — see
  `PrsOffsetOf()` lines ~369–379. The doc says only one level of member vars is
  supported; the source allows multiple levels for both `sizeof()` and `offset()`.

**Verified** (`Doc/HolyC.DD`): "There is a function available similar to sizeof which
provides the offset of a member of a class. It's called offset. You place the class name
and member inside as in offset(classname.membername). It has nothing to do with 16-bit
code. Both sizeof() and offset() only accept one level of member vars. That is, you
can't do sizeof(classname.membername.submembername)."

### 3.3.6 Meta-data

**Source-derived** (`Compiler/PrsVar.HC` lines ~660–690; `Doc/HolyC.DD`):
- Class members can have meta-data attached. Two meta-data types are currently used:
  `format` and `data`.
- Meta-data is parsed as a sequence of `TK_IDENT` tokens after the member
  declaration, with an optional string or expression value.

## 3.4 `lastclass`

**Verified** (`Compiler/PrsVar.HC` lines ~625–645; `Doc/HolyC.DD`):
- `lastclass` is a keyword used as a default argument.
- It is set to the class name of the **previous** argument.
- Example (from `Doc/HolyC.DD`):
  ```
  public U0 ClassRep2(CDoc *doc,U8 *_d,U8 *class_name=lastclass, ...)
  ```
- Used in `ClassRep`, `ClassRepD`, `DocForm`, `DocForm`, etc.

## 3.5 Built-in sub-int unions

**Verified** (`Doc/HolyC.DD`): "Some common unions are declared in KernelA.HH for 1,2,4
and 8 byte objects." These allow byte/word access to larger ints. Verified from
`Demo/SubIntAccess.HC`.

## 3.6 Pointers

**Source-derived** (`Compiler/PrsLib.HC`, `PrsClassNew()`):
- Pointers are handled by allocating `PTR_STARS_NUM+1` structures (one per `*` level).
- `PTR_STARS_NUM = 4` (`Kernel/KernelA.HH` line ~764).
- A pointer to a class is represented by `cmp.internal_types[RT_PTR]+ptr_stars_cnt`.
- `U0 *` is discouraged (`I0 *`/`U0 *` is zero-size) — the compiler warns:
  `LexWarn(cc,"use \"U8 *\" instead of \"U0 *\" at ")` (`Compiler/PrsVar.HC` lines
  ~360–365).

## 3.7 `static` class members

**Source-derived** (`Compiler/PrsVar.HC` lines ~540–570):
- `static` local vars are allocated on the code heap (JIT) or stored in the AOT data
  area (AOT).
- Static vars can be initialized with a constant expression.
- Static unions are not implemented.

## 3.8 Aliasing and `$$=`

**Verified** (`Doc/HolyC.DD`): `$$` in a class definition is the escape character for
the current member offset; two `$$` signs together produce a literal `$$`. `$$=` is
the explicit offset assignment.

## 3.9 Undocumented behaviors

- The class size is **not** aligned to the member alignment (verified from the source);
  classes are packed.
- `$$=` can move a member backward (negative offsets), and `neg_offset` is used to
  track the maximum backward movement. The class size is not adjusted for the negative
  offset — the negative offset is added to the class size (`tmpc->size+=tmpc->neg_offset`).
- The doc says only one level of member vars is supported by `sizeof`/`offset`, but
  the source for `offset()` supports multiple levels (`do { ... } while (Lex(cc)=='.')`).
  This is a discrepancy — see §3.10.

## 3.10 Discrepancies

| Doc claim | Source behavior |
|-----------|-----------------|
| "Both sizeof() and offset() only accept one level of member vars" | Both `sizeof()` and `offset()` accept multiple levels (verified in `PrsSizeOf()` vs `PrsOffsetOf()`) |
| "F32 is not implemented" | `F32`/`UF32` are NOT in the `internal_types_table` (`Compiler/CInit.HC` lines ~6–15); they appear in `ST_RAW_TYPES` (`Compiler/CInit.HC` line ~208) and in the raw-type defines (`Kernel/KernelA.HH` lines ~1575–1578) |
