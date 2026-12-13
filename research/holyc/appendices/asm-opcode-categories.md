# Appendix — Asm opcode categories

**Verified** (`Compiler/OpCodes.DD`): 325 `OPCODE` entries (the file is 1297 lines,
the entries are dense). The opcodes are organized by category. Below are the main
categories with representative opcodes.

## Categories

### Data movement
`MOV`, `PUSH`, `POP`, `PUSHA`, `POPNA`, `XCHG`, `MOV_CR0_EAX`, `MOV_CR0_RAX`, etc.

### Arithmetic
`ADD`, `ADC`, `SUB`, `SBB`, `MUL`, `IMUL`, `IMUL2`, `DIV`, `IDIV`, `NEG`, `NOT`,
`INC`, `DEC`, `AAM`, `AAS`, `AAA`, `AAD`, `DAA`, `DAS`, `CBW`, `CWDE`, `CDQE`,
`CWD`, `CDQ`, `CQO`, `BSWAP`

### Logical / bitwise
`AND`, `OR`, `XOR`, `NOT`, `BT`, `BTR`, `BTS`, `BSF`, `BSR`, `BSWAP`

### Comparison / jump
`CMP`, `TEST`, `JC`, `JE`, `JG`, `JL`, `JGE`, `JLE`, `JNE`, `JNO`, `JO`, `JB`, `JA`,
`JBE`, `JAE`, `JS`, `JNS`, `JP`, `JNP`, `JCXZ`, `JMP`, `CALL`, `RET`, `RET1`, `IRET`

### Conditional move
`CMOVNO`, `CMOVO`, `CMOVB`, `CMOVAE`, `CMOVE`, `CMOVNE`, `CMOVBE`, `CMOVA`, `CMOVS`,
`CMOVNS`, `CMOVP`, `CMOVNP`, `CMOVL`, `CMOVGE`, `CMOVLE`, `CMOVG`

### Shifts / rotates
`SHL`, `SHR`, `SAR`, `ROL`, `ROR`, `RCL`, `RCR`, `SHLD`, `SHRD`

### String / memory ops
`MOVS`, `STOS`, `LODS`, `SCAS`, `CMPS`, `REP`, `REPE`, `REPNE`, `REP_MOVS`, `REP_STOS`,
`REP_SCAS`, `REP_LODS`, `REP_CMPS`

### Control / flags
`CLC`, `CLD`, `CLI`, `CLTS`, `CMC`, `STC`, `STD`, `STI`, `INT`, `INT3`, `INTO`,
`SETP`, `SETNE`, `SETE`, `SETA`, `SETAE`, `SETB`, `SETBE`, `SETO`, `SETNS`, `SETNP`,
`SETG`, `SETGE`, `SETL`, `SETLE`, `SETNO`

### CPUID / MSR / system
`CPUID`, `WRMSR`, `RDMSR`, `RDTSC`, `PAUSE`, `WBINVD`, `CLFLUSH`, `INVLPG`, `VERW`,
`VERR`, `VERW`, `RDMSR`, `WRMSR`, `RDTSC`

### Floating point / SSE
`FLD`, `FSTP`, `FSTSW`, `FLD1`, `FLDL2T`, `FLDL2E`, `FLDPI`, `FLDLG2`, `FLDLN2`,
`FLDZ`, `FXCH`, `FTST`, `FXAM`, `FINIT`, `FNINIT`, `FSTCW`, `FLDCW`, `FXSAVE`,
`FXRSTOR`, `FCOM`, `FCOMP`, `FCOMI`, `FCLEX`, `FNFCLEX`, `FDECSTP`, `FINCSTP`,
`FFREE`, `FRNDINT`, `FSCALE`, `FXTRACT`, `FLD`, `FSTP`, `FADD`, `FSUB`, `FMUL`,
`FDIV`, `FCOM`, `FCOMP`, `FUCOM`, `FUCOMP`, `FSQRT`, `FABS`, `FCHS`, `FSQRT`

### Miscellaneous
`ENTER`, `LEAVE`, `VERW`, `CLFLUSH`, `INVLPG`, `CPUID`, `WRMSR`, `RDMSR`, `RDTSC`,
`PAUSE`, `WAIT`, `WBINVD`, `MOV_CR0_EAX`, `MOV_CR0_RAX`, `MOV_EAX_CR0`, `MOV_RAX_CR0`,
`MOV_CR2_EAX`, `MOV_CR2_RAX`, `MOV_EAX_CR2`, `MOV_RAX_CR2`, `MOV_CR3_EAX`, `MOV_CR3_RAX`,
`MOV_EAX_CR3`, `MOV_RAX_CR3`, `MOV_CR4_EAX`, `MOV_CR4_RAX`, `MOV_EAX_CR4`, `MOV_RAX_CR4`

## Note

The exact set of opcodes is in `Compiler/OpCodes.DD`. Many opcodes have non-standard
forms — e.g., `IMUL2` instead of `IMUL`, `MOV_CR0_EAX` instead of `MOV`.
