// T14 (HC-TYP-22): TempleOS uses postfix typecasting `expr(Type)`, not the C
// prefix form. Parse-only: the postfix cast must parse cleanly (the prefix
// form is rejected with "Use TempleOS postfix typecasting at ", HC-D010).
U0 T14()
{
  F64 d = 3.7;
  I64 i = d(I64);
}
