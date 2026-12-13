# HC-TEST — Minimal Conformance Test Cases

Each test states: input, expected result, the conformance requirement it checks,
and the source citation establishing the expectation.

**Evidence status.** No HolyC implementation was executed during this research.
All expected results are **Source-derived** (computed by reading the reference
compiler/runtime source) or **Inferred** (arithmetic/logical consequence of cited
source). None are experimentally verified. Tests marked ⚠ depend on x86-64
reference-implementation behavior (see `07-architecture.md` §2).

Expected *output text* for demos is quoted from the reference tree where the demo
prints it; where no reference output exists, the expected value is computed from
the cited semantics.

---

## T1 — Power operator precedence and associativity (HC-EXP-03)

```
U0 T1()
{
  I64 r=2``3``2;   // right-assoc: 2`(3`2) = 2`9 = 512
  "r=%d\n",r;
}
```
Expected: `r=512`.
Evidence: `` ` `` maps to `(PREC_EXP+ASSOCF_RIGHT)<<16+IC_POWER`
(`Compiler/CInit.HC` binary_ops table). Inferred arithmetic.

## T2 — Shift binds tighter than additive (HC-EXP-02)

```
U0 T2()
{
  I64 r=1<<2+3;    // HolyC: (1<<2)+3 = 7   (C would give 1<<5 = 32)
  "r=%d\n",r;
}
```
Expected: `r=7`.
Evidence: `PREC_EXP`(shifts, 0x10) binds tighter than `PREC_ADD`(0x24)
(`Compiler/CompilerA.HH` ~339–356; lower PREC value = tighter). Corroborated by
the lexer's own hex accumulation `i<<4+ch-'0'` being correct HolyC
(`Compiler/Lex.HC` ~519). Inferred arithmetic.

## T3 — No short-circuit evaluation (HC-EXP-16a)

```
I64 cnt;
I64 Inc() { cnt++; return 0; }

U0 T3()
{
  cnt=0;
  if (Inc() && Inc())
    "both ran\n";
  "cnt=%d\n",cnt;   // prints cnt=2 — BOTH calls ran
}
```
Expected: `cnt=2` (C would print `cnt=1`).
Evidence: `ICAndAnd` moves both operands into RDX/RCX before testing either
(`Compiler/BackB.HC`:30–49). Verified by backend inspection; ⚠ the specific
register usage is x86-64, the no-short-circuit *semantics* is not.

## T4 — Class layout is packed (HC-TYP-09)

```
class TestPacked
{
  U8  a;
  I64 b;    // offset 1, NOT 8 — no padding
  U16 c;    // offset 9
};

U0 T4()
{
  "sz=%d off=%d %d\n",
    sizeof(TestPacked),
    offset(TestPacked.b),
    offset(TestPacked.c);
}
```
Expected: `sz=11 off=1 9`.
Evidence: member offsets accumulate member sizes with no padding
(`PrsOffsetOf` sums `tmpm->offset`, `Compiler/PrsExp.HC` ~371–378; class size is
the running total). Inferred arithmetic.

## T5 — Sub-integer access via U64i/I64i unions (HC-TYP-05)

Adapted from `Demo/SubIntAccess.HC` (reference file, quoted):

```
I64 q=0xFEDCBA9876543210,q1;
q1=q.i16[2];       // LE bytes 4..5  = 0xBA98
q1=q.u8[5];        // byte 5         = 0xBA
q1=q.i32[1].u8[2]; // i32[1]=0xFEDCBA98, byte 2 = 0xDC
q1=q.i32[0].i8[1]; // i32[0]=0x76543210, byte 1 = 0x32
```
Expected (little-endian): `0xBA98`, `0xBA`, `0xDC`, `0x32`.
Evidence: union members `u8[]/i16[]/i32[]/u64/f64` overlay the 8-byte scalar
(`Kernel/KernelA.HH`:95,105 `U64i`/`I64i`; demo comment "Use I64 ... you will
have access to subbytes and subwords"). Inferred from little-endian byte order —
⚠ endianness is architecture-specific; the reference is x86-64 LE.

## T6 — Char const: 8 chars max, empty is 0, escapes (HC-LEX-21/22/23)

```
U0 T6()
{
  I64 k;
  k='';          // valid, 0
  "empty=%d\n",k;
  k='\x41';      // 'A'
  "esc=%c\n",k;
  k='12345678';  // 8 chars OK
}
```
Expected: `empty=0`, `esc=A`; the 8-char const compiles; a 9-char const raises
`"Char const limited to 8 chars at "`.
Evidence: `Compiler/Lex.HC` ~631–684 (loop `for (j=0;j<8;j++)`, breaks on `'`
with `k` zeroed; `\x` consumes exactly 2 hex digits).

## T7 — `1.` is a float; `1..5` is int+range (HC-LEX-15/18, HC-STM-06)

```
U0 T7()
{
  F64 f=1.;             // float 1.0, not int
  I64 i;
  for (i=1;i<=3;i++)
    switch (i) {
      case 1..3: "in range\n"; break;
    } end:
}
```
Expected: compiles; `1.` is `TK_F64`; `1..3` lexes as integer `1` + `..` + `3`.
Evidence: `Compiler/Lex.HC` ~559–570 — second `.` triggers `lex_is_int` with
`CCF_LAST_WAS_DOT`; single `.` enters `lex_float_start`.

## T8 — switch: bare `case:` auto-numbers (HC-STM-06)

Adapted from `Demo/NullCase.HC` (reference file):

```
switch (i) {
  case: "Zero\n";  break;  // value 0
  case: "One\n";   break;  // value 1 (prev+1)
  case 10: "Ten\n"; break; // value 10
  case: "Eleven\n"; break; // value 11
}
```
Expected: `i=0`→"Zero", `i=1`→"One", `i=10`→"Ten", `i=11`→"Eleven".
No `end:` is required for a bare-case switch (HC-STM-05; the reference file has
none — an earlier revision of this test appended a stray `} end:`, corrected by
the audit pass).
Evidence: `Demo/NullCase.HC` header comment "If no number for the case, it uses
one plus prev case number"; parser `Compiler/PrsStmt.HC` ~663–718.

## T9 — unclosed `start:` group is an error; bare switches need no `end:` (HC-STM-05/05a)

```
switch (i) { start: case 1: break; }   // start: group never closed by end:
```
Expected: compile error `"Missing 'end' at "`.
Evidence: `Compiler/PrsStmt.HC`:748–757 — at the closing `}` a sub-switch group
is still open (`head` non-empty), so `PrsKeyWord(cc)!=KW_END` fires.
**Audit-pass correction:** the earlier version of this test used
`switch (i) { case 1: break; }` (bare cases, no `end:`) and expected the same
error — that is **wrong**: with no `start:` group the `}` branch (:748–752)
ends the switch legally, and `Demo/NullCase.HC` ships without `end:`.
`end:` is mandatory only to close a `start:` group (HC-STM-05a).

## T10 — switch range limit (HC-STM-08)

```
switch (i) { case 0..0x20000: break; }   // span > 0xFFFF
```
Expected: compile error `"switch range error at "`.
Evidence: `Compiler/PrsStmt.HC`:771 `if (lo>hi || !(0<range<=0xFFFF))`.

## T11 — do..while requires semicolon (HC-STM-03)

```
do i++ while (i<10)      // missing ;
```
Expected: compile error `"Missing ';' at"`.
Evidence: `Compiler/PrsStmt.HC`:525.

## T12 — No arrays in function args (HC-TYP-19)

```
U0 Bad(U8 arr[10]) { }   // illegal
```
Expected: compile error `"No arrays in fun args at "`.
Evidence: `Compiler/PrsVar.HC`:257. Conforming alternative: `U8 *arr`.

## T13 — F32 is not a type (HC-TYP-03)

```
F32 x;    // illegal
```
Expected: compile error (`"Expecting type at "` — F32 not in
`internal_types_table`).
Evidence: `Compiler/CInit.HC`:1–17 (17 entries, no F32);
`Kernel/KernelA.HH`:1575–1576 (`//Not implemented`).

## T14 — Postfix typecast (HC-TYP-22)

```
F64 d=3.7;
I64 i=d(I64);          // postfix form
"I=%d\n",i;
```
Expected: `I=3` (truncation toward zero, reference float→int conversion).
Evidence: postfix usage in `Demo/ClassMeta.HC`:58, `Demo/CompileDemo.HC`:16;
`Doc/HolyC.DD`:57 ("TempleOS follows normal C float<-->int conversion"). ⚠
truncation direction is the reference backend's behavior.

## T15 — Single base class limit (HC-TYP-08)

```
class A { U8 a; };
class B : A { U8 b; };
class C : B : A { U8 c; };   // two bases — illegal
```
Expected (third line): compile error `"Only one base class allowed at this time at "`.
Evidence: `Compiler/PrsStmt.HC`:49.

## T16 — sizeof multi-level (HC-TYP-11) — doc discrepancy

```
class Inner { U8 x; U16 y; };
class Outer { Inner in; U32 z; };
U0 T16()
{
  "s=%d o=%d\n",sizeof(Outer.in.y),offset(Outer.in.y);
}
```
Expected per **source**: `s=3 o=1` (source loops over `.`; `Compiler/PrsExp.HC`
~331–345, ~371–378). Per **doc** (`Doc/HolyC.DD`:232): this should be rejected.
Implementations must choose and document. Marked as a conformance gap.

## T17 — No `continue`; goto is the alternative (HC-STM-01)

```
for (I64 i=0;i<5;i++) {
  if (i==2) goto next;    // continue does not exist
  "%d\n",i;
  next:;
}
```
Expected: prints 0,1,3,4. A `continue` token is not a keyword — it parses as an
identifier and fails resolution.
Evidence: `Doc/HolyC.DD` ("There is no continue stmt. Use goto."); keyword list
`Kernel/KernelA.HH` ~2079–2122 has no `continue`.

## T18 — `&&` with side effects, count side (HC-EXP-16a, variant)

```
I64 n=0;
Bool Side() { n++; return TRUE; }
U0 T18()
{
  n=0;
  I64 r=FALSE || Side();
  "n=%d r=%d\n",n,r;   // n=1
  n=0;
  r=Side() || Side();  // BOTH run in the reference
  "n=%d\n",n;          // n=2  (C: n=1)
}
```
Expected: `n=1 r=1` then `n=2`.
Evidence: `ICOrOr` materializes both operands (`Compiler/BackB.HC`:51–73).

## T19 — `throw`/`catch` message plumbing (HC-STM-12/14)

Adapted from `Demo/Exceptions.HC` (reference file): a `throw('Point1')` inside
`try` is caught by the enclosing `catch`, where `Fs->except_ch` equals the thrown
≤8-char value and `Fs->catch_except=TRUE` stops handler search.
Expected: handler runs exactly once for the innermost matching frame chain; the
message char string matches the thrown literal.
Evidence: `Kernel/KExcept.HC` ~84–114 (`throw`), `Demo/Exceptions.HC` (usage),
`Doc/HolyC.DD` ~229 (semantics). ⚠ depends on kernel exception runtime.

## T20 — `%%`/`%Z` table lookup format (HC-STR-01/02)

```
"Day Name:%03tZ\n\n\n",3,"ST_DAYS_OF_WEEK";
```
Expected: prints the 4th (index 3) NUL-separated entry of the `ST_DAYS_OF_WEEK`
define string, truncated to a 3-char field.
Evidence: `%Z` → `DefineSub(index, define_name)` (`Kernel/StrPrint.HC`:379–384);
`t` → `PRTF_TRUNCATE` (:283–285); truncation in `OutStr` (:27–28); usage
`Demo/DateTime.HC`:9,11. Resolves AUDIT uncertainty #1.

## T21 — Doc-mode script tokens join identifiers (HC-LEX-08)

In **doc mode only**, a `DOCT_SHIFTED_Y` entry synthesized as `TK_SUPERSCRIPT`
(0x001) inside an identifier is folded into the identifier as `>`:

```
(inside a .DD source)  x<SPSCRIPT>y   // tokenizes as one identifier "x>y"
```
In **plain-text mode** a literal `>` (0x3E) is NOT an identifier-continuation
character (`char_bmp_alpha_numeric`, `Kernel/StrA.HC`:330–333, covers only
`@A–Z[\]^_a–z{|}~`-class bytes and digits), so `a>b` tokenizes as three tokens
`a`, `>`, `b`.
Evidence: `Compiler/Lex.HC` ~478–492 (TK_SUPERSCRIPT/SUBSCRIPT/NORMALSCRIPT →
`>`/`<`/`=` inside the identifier buffer); bitmap decode from `Kernel/StrA.HC`.
Inferred from bitmap; the doc-mode path is source-supported.

## T22 — Nested block comments (HC-LEX-06a)

```
/* outer /* inner */ still comment */ I64 x;
```
Expected: compiles; the whole span is one comment.
Evidence: depth counter `j` in `Compiler/Lex.HC` ~1121–1143. C does not nest
block comments — this is a HolyC divergence.

## T23 — switch with no matching case and no `default:` (HC-STM-10)

```
I64 i = 5;
switch (i) {
  case 1: "one\n"; break;
  case 2: "two\n"; break;
}
"after\n";
```
Expected: neither case matches; with no `default:` present, execution resumes
immediately after the switch — `"after\n"` prints. No error, no hang, no
fall-through into any case body.
Evidence (Source-derived trace, audit pass / ZealC-audit U5): the jump table is
pre-filled with the default label for every slot (`PrsStmt.HC`:773
`MemSetI64(jmp_table,lb_dft,range)`); with no `default:` the label is emitted
after the whole switch (:764–765); `ICSwitch` emits `CMP value,hi; JAE lb_dft`
plus the computed table jump (`BackC.HC`:649–667), so unmatched in-range values
(empty slots) and out-of-range values both land on the post-switch label.
Bare-case form (no `end:` needed, HC-STM-05). Identical in ZealC
(`PrsStmt`/`BackC` 0-diff). Not executed.
