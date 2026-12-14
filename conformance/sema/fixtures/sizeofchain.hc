// HC-TYP-11: sizeof/offset accept multiple levels of member access.
class Inner { U8 a; I64i b; };
class Outer { Inner in; U8 tail; };
Outer o;
U0 f() {
    sizeof(Outer.in);
    sizeof(Outer.in.b);
    offset(Outer.in.b);
    o.in.a;
    return 0;
}
