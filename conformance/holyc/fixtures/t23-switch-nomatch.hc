// T23 (HC-STM-10): a switch with no matching case and no `default:` resumes
// after the switch (the jump table is pre-filled with the default label).
// Execution gate (M4): the run prints exactly "after".
U0 T23()
{
  I64i i = 5;
  switch (i)
  {
    case 1: "one\n"; break;
    case 2: "two\n"; break;
  }
  "after\n";
}
