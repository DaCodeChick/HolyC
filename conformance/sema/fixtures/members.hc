// HC-TYP-11: unknown member and non-class member path.
class P { U8 x; };
I64i n;
U0 F() {
    sizeof(P.z);
    sizeof(n.w);
}
