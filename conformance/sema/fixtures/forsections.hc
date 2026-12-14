// HC-STM-04: for() sections may each be empty; s1 is a statement,
// s2 an expression, s3 an optional statement. Clean run.
U0 f() {
    I64i i;
    for (;;) ;
    for (i = 0; i < 4; i = i + 1) ;
    for (i = 0;;) break;
    return 0;
}
