// T7 — `1.` is a float; `1..3` is int range in a case (HC-LEX-15/18, HC-STM-06).
U0 T7()
{
  F64 f=1.;
  I64i i;
  "f=%d\n",i+f;
  for (i=1;i<=3;i++)
    switch (i) {
      case 1..3: "in range\n"; break;
    } end:
}
