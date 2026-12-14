// T6 — char const: empty is 0; \x escape (HC-LEX-21/22/23).
U0 T6()
{
  I64i k;
  k='';
  "empty=%d\n",k;
  k='\x41';
  "esc=%c\n",k;
}
