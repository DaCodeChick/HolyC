// T4 — class layout is packed (HC-TYP-09): no padding between members.
class TestPacked
{
  U8 a;
  I64i b;   // offset 1, NOT 8 — no padding
  U16i c;   // offset 9
};

U0 T4()
{
  "sz=%d off=%d %d\n",
    sizeof(TestPacked),
    offset(TestPacked.b),
    offset(TestPacked.c);
}
