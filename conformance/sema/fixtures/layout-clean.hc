// HC-TYP-02/08/09/10/11/14/16/22 + F19 + implicit calls + built-ins:
// a clean semantic program exercising the resolved surface.
class Point { I64i x; I64i y; };
class P3 : Point { U8 z; };
P3 origin;
I64i Sum(P3 *p) { return p->x + p->y + p->z; }
I64i V(I64i a, ...) { return argc; }
I64i F() {
    sizeof(Point);
    sizeof(P3.x);
    offset(P3.z);
    I64i c=Carry();
    return Sum(&origin) + V(1,2,3) + c;
}
"%d\n", F;
'!';
