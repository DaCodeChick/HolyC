// T2 — shifts bind tighter than additive (HC-EXP-02): (1<<2)+3 = 7.
U0 T2()
{
  I64i r=1<<2+3;
  "r=%d\n",r;
}
