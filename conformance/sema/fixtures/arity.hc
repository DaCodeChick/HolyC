// HC-EXP-14 / HC-FUN-03: arity vs declaration, defaults, empty slots.
I64i Add(I64i a, I64i b);
I64i Def(I64i a, I64i b=5);
U0 Tweak() {
    Add(1,2);
    Add(1);
    Def(1);
    Def(,9);
    Def(1,2,3);
}
