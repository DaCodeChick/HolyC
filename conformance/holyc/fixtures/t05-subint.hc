// T5 — sub-integer access via the scalar's union view (HC-TYP-05), LE.
U0 T5()
{
  I64i q=0xFEDCBA9876543210,q1;
  q1=q.i16[2];
  "a=%x\n",q1;
  q1=q.u8[5];
  "b=%x\n",q1;
  q1=q.i32[1].u8[2];
  "c=%x\n",q1;
  q1=q.i32[0].i8[1];
  "d=%x\n",q1;
}
