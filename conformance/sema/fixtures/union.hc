// HC-TYP-17: ordinary union layout is accepted and laid out (the
// reference lays unions out fully; only static inline unions are the
// unsupported condition — HC-C033 does not fire here).
union U { U8 a; I64i b; I8i i8[8]; };
class C { U8 tag; union { U8 b; U32i w; U8i bytes[4]; }; U8 tail; };
I64i union I64 { I64i i64; U8 i8[8]; };
union { U8 raw; U32i word; } anon;
U u;
C c;
U0 f() {
    sizeof(U);
    sizeof(C);
    offset(C.b);
    offset(C.tail);
    u.a;
    c.b;
    anon.word;
    return 0;
}
