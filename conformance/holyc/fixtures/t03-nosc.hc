// T3 — no short-circuit evaluation (HC-EXP-16a): both operands of && run.
I64i cnt;
I64i Inc() { cnt++; return 0; }

U0 T3()
{
  cnt=0;
  if (Inc() && Inc())
    "both ran\n";
  "cnt=%d\n",cnt;
}
