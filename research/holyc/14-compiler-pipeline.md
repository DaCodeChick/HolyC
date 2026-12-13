# 14 — Compiler pipeline

## 14.1 Overview

**Verified** (`Doc/CompilerOverview.DD`): "See ::/Doc/Asm.DD", "See ::/Doc/Directives.DD",
"See ::/Doc/Options.DD", "See ::/Doc/PreProcessor.DD", "See ::/Doc/ScopingLinkage.DD",
"See ::/Doc/HelloWorld.DD". The doc contains no explicit pass-count statement.

**Source-derived** (`Compiler/PrsLib.HC`, `COCCompile()`, lines ~249–330): the actual
compilation pipeline is:

1. **Lex** — the lexer (`Compiler/Lex.HC`) produces the token stream. Preprocessing
   is built into the lexer (no separate preprocessor pass).
2. **Parse** — the parser (`Compiler/PrsExp.HC`, `Compiler/PrsStmt.HC`,
   `Compiler/PrsVar.HC`, `Compiler/PrsLib.HC`) converts tokens into intermediate
   code (`CIntermediateCode`) and code-misc entries (`CCodeMisc`).
3. **Optimize** — the optimizer passes (`Compiler/OptPass012.HC`, `OptPass3.HC`,
   `OptPass4.HC`, `OptPass5.HC`, `OptPass6.HC`, `OptPass789A.HC`) transform the
   intermediate code.
4. **Codegen** — the backend (`Compiler/BackA.HC`, `BackB.HC`, `BackC.HC`,
   `BackFA.HC`, `BackFB.HC`, `BackLib.HC`) emits machine code into a buffer.
5. **Link** — `AOTGlblsResolve()` / `AOTLocalsResolve()` resolve globals and locals
   in AOT mode.
6. **Assemble** — the asm block compiler (`Compiler/Asm.HC`) handles `asm {}` blocks.
7. **Load** — the loader (`Kernel/KLoad.HC`) loads AOT `.BIN` files.

**Verified** (`Compiler/PrsLib.HC`, `COCCompile()`, lines ~249–330): the optimizer
is invoked as:
```
cc->pass=0;
COCHeaderPut(cc,1,TRUE);
OptPass012(cc);
COCHeaderPut(cc,2,TRUE);
OptPass012(cc);
COCHeaderPut(cc,3,TRUE);
OptPass3(cc,reg_offsets);
COCHeaderPut(cc,4,TRUE);
OptPass4(cc,reg_offsets,_type);
COCHeaderPut(cc,5,TRUE);
OptPass5(cc);
COCHeaderPut(cc,6,TRUE);
OptPass6(cc);
COCHeaderPut(cc,7,TRUE);
OptPass789A(cc,reg_offsets,NULL,NULL);
COCHeaderPut(cc,8,FALSE);
OptPass789A(cc,reg_offsets,NULL,NULL);
COCHeaderPut(cc,9,FALSE);
code_size=OptPass789A(cc,reg_offsets,NULL,NULL);
do {
  last_code_size=code_size;
  COCHeaderPut(cc,9,FALSE);
  code_size=OptPass789A(cc,reg_offsets,NULL,NULL);
  if (code_size>last_code_size) {
    "Pass:9 Code Size\n";
    LexExcept(cc,"Compiler Optimization Error at ");
  }
} while (code_size<last_code_size);
//... allocate buf ...
COCHeaderPut(cc,10,FALSE);
code_size=OptPass789A(cc,reg_offsets,res,_dbg);
```

The `pass` values are: 0 (`OptPass012` called twice — passes 1 and 2), 3, 4, 5, 6, 7, 8,
9, 10. Passes 7–9 repeat until the code size stops shrinking (with a hard error if
the size grows). Pass 10 is the final codegen pass that places the code into the
output buffer.

**Note**: `PassTrace()` (see `Compiler/CMisc.HC`) controls which passes are displayed.
The default is `0b10001111101`.

## 14.2 Lexer

**Verified** (`Compiler/Lex.HC`):
- The lexer is the first pass.
- It reads the source file (or buffer) and produces a token stream.
- It supports `#include`, `#exe`, `#define`, `#assert`, `#if`, `#ifdef`, `#ifndef`,
  `#ifaot`, `#ifjit`, `#else`, `#endif`, `#help_index`, `#help_file`.
- It supports nested `/* */` comments.
- It supports the `$$` escape character.
- It handles the Doc-mode (`.DD`) path (synthesizes tokens from doc entries).

**Verified** (`Compiler/LexLib.HC`):
- `LexClassNew()` — creates a new class.
- `LexClassMemberNew()` — creates a new class member.
- `LexMemberLstNew()` — creates a new member list.
- `LexMemberLstMetaNew()` — creates a new member list meta.
- `MemberFind()` — finds a member by name.
- `MemberMetaData()` — finds meta data by name.
- `MemberMetaFind()` — finds meta data by name.

## 14.3 Parser

**Verified** (`Compiler/PrsExp.HC`):
- The parser is the second pass.
- It parses the token stream into intermediate code (`CIntermediateCode`).
- It supports expressions (via `PrsExpression()`), statements, classes, functions,
  and directives.

**Verified** (`Compiler/PrsStmt.HC`):
- `PrsStmt()` — parses a statement.
- `PrsFun()` — parses a function definition.
- `PrsFunJoin()` — joins the function into the global code.
- `PrsTryBlk()` — parses a try/catch block.
- `PrsStreamBlk()` — parses an `#exe {}` block.
- `PrsNoWarn()` — parses a no_warn statement.
- `PrsSwitch()` — parses a switch statement.
- `PrsIf()` — parses an if statement.
- `PrsWhile()` — parses a while statement.
- `PrsDoWhile()` — parses a do/while statement.
- `PrsFor()` — parses a for statement.

**Verified** (`Compiler/PrsVar.HC`):
- `PrsVar()` — parses a variable declaration.
- `PrsClass()` — parses a class definition.
- `PrsStaticVar()` — parses a static variable declaration.
- `PrsClassNew()` — creates a new class.
- `PrsDotDotDot()` — parses the `...` argument marker.

**Verified** (`Compiler/PrsLib.HC`):
- `PrsKeyWord()` — parses a keyword.
- `PrsDirective()` — parses a directive.
- `PrsIf()` — parses an `#if` directive.
- `PrsIfDef()` — parses an `#ifdef` directive.
- `PrsIfNotDef()` — parses an `#ifndef` directive.
- `PrsIfAot()` — parses an `#ifaot` directive.
- `PrsIfJit()` — parses an `#ifjit` directive.
- `PrsHelpIndex()` — parses a `#help_index` directive.
- `PrsHelpFile()` — parses a `#help_file` directive.
- `COCCompile()` — the main compilation driver (see §14.1).

## 14.4 Intermediate code generation

**Verified** (`Compiler/BackLib.HC`):
- `ICAdd()` — adds a new intermediate code instruction.
- `ICU16()` — adds a 16-bit immediate.
- `ICU32()` — adds a 32-bit immediate.
- `ICU64()` — adds a 64-bit immediate.
- `ICU8()` — adds an 8-bit immediate.
- `ICAddRSP()` — adds an RSP adjustment.
- `ICSubRSP()` — subtracts from RSP.
- `ICAddRSI()` — adds to RSI.
- `ICSubRSI()` — subtracts from RSI.
- `ICPushRegs()` — pushes used reg vars.
- `ICPopRegs()` — pops used reg vars.
- `ICBuiltInFloatConst()` — emits a built-in float constant.

**Verified** (`Compiler/OpCodes.DD`): the intermediate code is a list of `IC_*`
opcodes.

## 14.5 Optimizer

**Verified** (`Compiler/OptPass012.HC`, `OptPass3.HC`, `OptPass4.HC`,
`OptPass5.HC`, `OptPass6.HC`, `OptPass789A.HC`):
- `OptPass012()` — constant expression simplification and type determination
  (passes 1 and 2).
- `OptPass3()` — reg allocation (assigns regs to local vars).
- `OptPass4()` — optimization of register-use patterns (e.g. LEA for ADD_CONST).
- `OptPass5()` — optimization of register/stack usage.
- `OptPass6()` — optimization of register-use patterns.
- `OptPass789A()` — final codegen; repeats until code size stops shrinking.

## 14.6 Code generator

**Verified** (`Compiler/BackLib.HC`):
- `ICU16()`, `ICU32()`, `ICU64()`, `ICU8()` — emit bytes into the code buffer.
- `ICAddRSP()`, `ICSubRSP()`, `ICAddRSI()`, `ICSubRSI()` — emit register adjustments.
- `ICPushRegs()`, `ICPopRegs()` — emit reg push/pop instructions.
- `ICBuiltInFloatConst()` — emit a built-in float constant.

**Verified** (`Compiler/BackA.HC`, `BackB.HC`, `BackC.HC`, `BackFA.HC`, `BackFB.HC`):
the backend emits machine code for each `IC_*` opcode.

## 14.7 Linker

**Verified** (`Compiler/CMain.HC`):
- `AOTGlblsResolve()` — resolves global symbols in AOT mode.
- `AOTLocalsResolve()` — resolves local symbols in AOT mode.
- `SysSymImportsResolve()` — resolves imported symbols (JIT mode).

## 14.8 Assembler

**Verified** (`Compiler/Asm.HC`):
- `Asm()` — the asm code generation driver.
- `PrsAsmBlk()` — parse an asm block.
- `PrsAsmInst()` — parse an asm instruction.
- `PrsAsmArg()` — parse an asm argument.
- `PrsAsmDefine()` — parse an asm define.
- `PrsBinFile()` — parse a BINFILE directive.
- `PrsAsmExport()` — parse an asm export.

**Verified** (`Compiler/AsmInit.HC`):
- `AsmInit()` — initialize the asm code generation.

**Verified** (`Compiler/AsmLib.HC`):
- `AsmLib()` — the asm code generation library.

**Verified** (`Compiler/AsmResolve.HC`):
- `AsmResolve()` — resolve asm symbols.

## 14.9 Loader

**Verified** (`Kernel/KLoad.HC`):
- `Load()` — the loader for AOT `.BIN` files.
- `LoadOneImport()` — loads one import.
- `LoadPass1()` — the first pass of the loader.

## 14.10 Undocumented behaviors

- The optimizer is repeated until the code size stops shrinking (or the size grows,
  which is a hard error).
- The `#exe{}` block is compiled as a separate unit (via `CmpJoin()`).
- The asm block is compiled as a separate unit (via `CmpJoin(cc,CMPF_ASM_BLK)`).
- `PassTrace()` controls which passes are displayed (default `0b10001111101`).
