// T8 (HC-STM-06, HC-STM-05): bare `case:` labels auto-number (one plus the
// previous case's value; the counter continues from an explicit value), and
// a bare-case switch needs no `end:`. Execution gate (M4): i = 0..11 selects
// a→b→(8×d, default)→j(10)→k(11, continuing from 10).
U0 T8()
{
  I64i i;
  for (i = 0; i < 12; i++)
  {
    switch (i)
    {
      case: "a"; break;
      case: "b"; break;
      case 10: "j"; break;
      case: "k"; break;
      default: "d"; break;
    }
  }
  "\n";
}
