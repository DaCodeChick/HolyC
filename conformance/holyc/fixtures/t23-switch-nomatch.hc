// T23 (HC-STM-10): a switch with no matching case and no `default:` resumes
// after the switch (the jump table is pre-filled with the default label).
// Parse-only: the form must parse cleanly; the runtime fall-through is M2.
U0 T23()
{
  I64 i = 5;
  switch (i)
  {
    case 1: "one\n"; break;
    case 2: "two\n"; break;
  }
  "after\n";
}
