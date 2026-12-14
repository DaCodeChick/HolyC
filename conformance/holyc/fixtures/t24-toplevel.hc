// T24 — top-level auto-execution (HC-STM-22 / F19): statements outside
// functions run in source order on start-up (the synthetic __holyc_init).
I64i n;
n = 40 + 2;
"n=%d\n", n;
for (I64i i = 0; i < 3; i++)
  n = n + i;
"final=%d\n", n;
