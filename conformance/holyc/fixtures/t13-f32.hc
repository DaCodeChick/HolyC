// T13 (HC-TYP-03): F32 is not a type — `Compiler/CInit.HC` lists 17 internal
// types with no F32, and `Kernel/KernelA.HH`:1575 marks it "//Not implemented".
// Parse-only: the unknown type is the diagnostic ("Expecting type at ",
// HC-D034).
F32 x;
