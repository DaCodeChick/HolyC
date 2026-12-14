// T9 (HC-STM-05/05a): a `start:` group must be closed by `end:`; the
// reference errors "Missing 'end' at " (`Compiler/PrsStmt.HC`:757). The
// `break` in the case body is legal (a switch is a break-target scope); the
// unclosed `start:` group is the diagnostic under test.
U0 T9(I64 i)
{
  switch (i)
  {
    start: case 1: break;
  }
}
