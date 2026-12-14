// HC-EXP-16: operands compile left-to-right into the precedence stack;
// at the sema level the gate is that mixed operands (calls, assignments,
// member accesses) analyze cleanly with no diagnostics. The evaluation
// *order* itself is observable only in generated code — M3 execution.
I64i Val(I64i a, I64i b) { return a - b; }
class P { I64i m; };
U0 f() {
    I64i x;
    P p;
    x = Val(1, 2) + (x = 3) - p.m * 2;
    return 0;
}
