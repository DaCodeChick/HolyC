// T10 (HC-STM-08, HC-D019): a case range wider than 0xFFFF values is an
// error (the reference's range validation at PrsStmt.HC :770–771).
U0 T10()
{
  I64i i = 1;
  switch (i)
  {
    case 0...70000: "x\n"; break;
  }
}
