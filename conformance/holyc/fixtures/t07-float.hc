// T7 — `1.` is a float; a case range takes the VERIFIED three-dot
// spelling (`1...3`; HC-LEX-15/18, HC-STM-06, reference PrsStmt.HC:697
// TK_ELLIPSIS). The corpus test-case document's two-dot spelling
// (`1..3`) is wrong versus the reference — TK_DOT_DOT is never consumed
// by the reference parser — and is left untouched there as an immutable
// research record; this fixture uses the corrected spelling. `i` is
// initialized so the `%d` of the float word is deterministic (the
// bit pattern of 1.0).
U0 T7()
{
  F64 f=1.;
  I64i i=0;
  "f=%d\n",i+f;
  for (i=1;i<=3;i++)
    switch (i) {
      case 1...3: "in range\n"; break;
    } end:
}
