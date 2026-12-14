// T8 (HC-STM-06, HC-STM-05): bare `case:` labels auto-number (one plus the
// previous case); a bare-case switch needs no `end:`. `break` in a case body
// is legal. Parse-only conformance: the form must parse cleanly; runtime case
// numbering is M2.
U0 T8(I64 i)
{
  switch (i)
  {
    case: a = 1; break;
    case: a = 2; break;
    case 10: a = 3; break;
    case: a = 4; break;
  }
}
