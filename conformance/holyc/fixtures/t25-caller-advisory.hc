// T25 (advisory — `Caller(i)` edge semantics): the frame-pointer chain
// walk is pinned only by *liveness* here — chain values are code
// addresses and therefore target/build shaped, never pinned verbatim.
// `Caller(1)` from a called function reports a live chain entry (the
// reference's `while (num--) rbp = *rbp; return [rbp+8]` walk with the
// NULL/non-decreasing guards); `Caller(0)` reports the entry's own
// return address. Out-of-range indices terminate at a guard (NULL).
U0 CF(I64i k)
{
  I64i a = Caller(k)(I64i);
  "k=%d live=%d\n", k, a != 0;
}
U0 T25()
{
  CF(1);
  CF(0);
}
