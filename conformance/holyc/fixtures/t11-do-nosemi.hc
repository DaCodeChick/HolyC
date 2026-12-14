// T11 (HC-STM-03): `do ... while (...)` requires a terminating `;`
// (`Compiler/PrsStmt.HC`:525). Parse-only: the missing `;` is the diagnostic
// ("Missing ';' at", HC-D044).
U0 T11()
{
  I64 i;
  do i++ while (i < 10)
}
