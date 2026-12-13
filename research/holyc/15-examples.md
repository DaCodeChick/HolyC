# 15 — Examples

These examples are quoted from the TempleOS reference repository (read-only). They are
illustrative, not guaranteed to compile in isolation.

## 15.1 Exceptions

From `Demo/Exceptions.HC`:
```
U0 D1()
{
  "D1\n";
  if (Prompt(1)) throw('Point1');
  if (Prompt(2)) throw('Point2');
}

U0 D2()
{
  "D2\n";
  try {
    D1;
    if (Prompt(4)) throw('Point4');
  } catch {
    "D2 hndlr\n"
	  "Ch:%c:%P\n",Fs->except_ch,Fs->except_callers[0];
    if (Fs->except_ch=='Point1') {
      "Caught in D2\n";
      Fs->catch_except=TRUE;
    }
  }
}

U0 Demo()
{
  try {
    D2;
    if (Prompt(3)) throw('Point3');
  } catch {
    "Demo hndlr\n"
	  "Ch:%c:%P\n",Fs->except_ch,Fs->except_callers[0];
    Fs->catch_except=TRUE;
  }
}

Demo;
```

## 15.2 Carry

From `Demo/Carry.HC`:
```
U0 BigCnt()
{
  U64 lo=0,hi=0;
  "BigCnt\n";
  while (hi<0x10) {
    lo+=1<<58;
    hi+=Carry;
    "%016X %016X\n",hi,lo;
  }
}

BigCnt;
```

> Attribution note (architecture-verification pass, 2026-12-12): `Carry` is
> an `_intern IC_CARRY` builtin declared at `Kernel/KernelB.HH`:251 (an
> earlier text elsewhere in this corpus cited `KernelA.HH` in error — see
> `AUDIT.md` §7). Its correctness depends on flag adjacency between
> `lo+=1<<58` and `hi+=Carry`; the demo's own header comment says
> "Unassemble to make sure it is right".

## 15.3 Sub-switch

From `Demo/SubSwitch.HC`:
```
U0 SubSwitch()
{
  I64 i;
  for (i=0;i<10;i++)
    switch (i) {
      case 0: "Zero ";	break;
      case 2: "Two ";	break;
      case 4: "Four ";	break;
      start:
	"[";
	case 1: "One";	break;
	case 3: "Three";break;
	case 5: "Five";	break;
      end:
	"] ";
	break;
    }
  '\n';
}

SubSwitch;
```

## 15.4 Null-case switch

From `Demo/NullCase.HC`:
```
U0 NullCase()
{
  I64 i;
  for (i=0;i<20;i++)
    switch (i) {
      case: "Zero\n";	break; //Starts at zero
      case: "One\n";	break; //One plus prev case.
      case: "Two\n";	break;
      case: "Three\n";	break;
      case 10: "Ten\n";	break;
      case: "Eleven\n";	break; //One plus prev case.
    }
}

NullCase;
```

## 15.5 Sub-int access

From `Demo/SubIntAccess.HC`:
```
I64 q=0xFEDCBA9876543210,q1;

"q\t\t=%016X\n",q;
q1=q.i16[2];
"q.i16[2]\t=%016X\n",q1;
q1=q.u8[5];
"q.u8[5]\t\t=%016X\n",q1;
q1=q.i32[1].u8[2];
"q.i32[1].u8[2]\t=%016X\n",q1;
q1=q.i32[0].i8[1];
"q.i32[0].i8[1]\t=%016X\n",q1;
```

## 15.6 Last class

From `Demo/LastClass.HC`:
```
U0 StructName(U8 *d,U8 *class_name=lastclass)
{//lastclass is the prev fun arg's class as a string.
  "%X is a \"%s\".\n",d,class_name;
}

class Student
{
  Student *next;
  I64 age;
  U8 name[32];
} a;

class School
{
  U8 name[32];
  Student *students;
} s;

I64 i;

StructName(Fs);
StructName(&a);
StructName(&s);
StructName(&i);
PressAKey;

//lastclass is used in ClassRep() and ClassRepD().
ClassRepD(Gs);
PressAKey;

ClassRep(Fs);
```

## 15.7 Class metadata

From `Demo/ClassMeta.HC`:
```
U0 RankOut(I64 i)
{
  " %z",i,"Cadet\0Ensign\0Captain\0Admiral\0President\0";
}

class Test1Struct
{
  I64 age	print_str "%2d" dft_val 38;
  I64 color	dft_val RED; //Accepts expressions
  I64 rank	print_str "%1d" dft_val 6/2 output_fun &RankOut;
};

class Test2Struct
{
  I64 age	 print_str "%2d" dft_val 38 percentile 54.20;
  I64 rank	 print_str "%1d" dft_val 5;
  I64 serial_num print_str "%6d" dft_val 123456;
};

U0 DumpStruct(U8 *_d,U8 *class_name=lastclass)
{//lastclass is keyword.  See ::/Demo/LastClass.HC.
  CHashClass *tmpc=HashFind(class_name,Fs->hash_table,HTT_CLASS);
  U8 *print_str;
  I64 *q,dft_val;
  U0 (* fp_output_fun)(I64 i);
  F64 percentile;
  if (!tmpc) return;
  CMemberLst *ml;
  ml=tmpc->member_lst_and_root;
  while (ml) {
    "%s:",ml->str;

    //All our items are I64's.	If you want, you can check
    //the data type of the member var.  See ClassRep().
    q=_d+ml->offset;

    if (print_str=MemberMetaData("print_str",ml))
      "" print_str,*q;

      //This is slightly ambiguous -- if no meta is present it will return zero.
    if (dft_val=MemberMetaData("dft_val",ml))
      " default:%d",dft_val;

      //This corrects for the ambiguity, allowing zero percentile.
    if (MemberMetaFind("percentile",ml)) {//check if it exists
//We could use the CMemberLstMeta structure returned by
      //MemberMetaFind() and save a search.
      percentile=MemberMetaData("percentile",ml)(F64);
      " percentile: %5.2f",percentile;
    }

    if (fp_output_fun=MemberMetaData("output_fun",ml))
      (*fp_output_fun)(*q);
    '\n';
    ml=ml->next;
  }
}

Test1Struct t1;
t1.age=44;
t1.rank=3;

DumpStruct(&t1);

Test2Struct t2;
t2.age=22;
t2.rank=2;
t2.serial_num=55555;

DumpStruct(&t2);
```

## 15.8 Glbl vars and static initialization

From `Demo/GlblVars.HC`:
```
class Test
{
  I32 time;
  U8 name[8];
};

Test g1[]={
  {10,"Name1"},
  {(tS%10.0)*100,"Name2"}, //Dynamic initialization
  {30,"Name3"}
};

D(g1,sizeof(g1));
"Time 1:%d\n",g1[1].time;

U0 Main1()
{
  static Test s1[]={
  {10,"Static1"},
	{(tS%10.0)*100,"Static2"}, //Dynamic initialization
	{30,"Static3"}
  };
  D(s1,sizeof(s1));
  "Time 2:%d\n",s1[1].time;
}

Main1;
```

## 15.9 Asm + HolyC

From `Demo/Asm/AsmAndC1.HC`:
```
asm {
//Opcodes are slightly different to make writing my x86_64 assembler easier.
//See ::/Compiler/OpCodes.DD.

	IMPORT	Beep;

_BEEPS::
//You can always clobber RAX,RBX,RCX,RDX,R8,R9.  The compiler expects that.
//See REGG_CLOBBERED and REGG_STK_TMP.
	PUSH	RBP
	MOV	RBP,RSP
	MOV	RCX,U64 SF_ARG1[RBP]  //SF_ARG1

@@05:	PUSH	RCX
//U0 Beep(I8 ona=62,Bool busy=FALSE)
	PUSH	FALSE	//Do not busy (spin) wait
	PUSH	62	//500 Hz
	CALL	Beep
	POP	RCX
	LOOP	@@05

	POP	RBP
	RET1	8	//Use special return. Pop one arg off of stack.

//HolyC return vals are in RAX.  This function has no return value.
}

//_extern binds a asm sym to a function.
//My convention is to put an underscore
//on C callable asm routines.
_extern _BEEPS U0 Beeps(I64 cnt);

I64 AsmAndC1()
{
  I64 noreg i;	//Normally this would be stored in a reg
//Check by unassembling with Uf("AsmAndC1").

  i=GetI64("Num of beeps 1-5 (%d):",3,1,5);
  Beeps(i);

  asm {
//You can clobber RAX,RBX,RCX,RDX.  The compiler expects that.

    IMPORT	Snd; //Import an not use & or don't import and use &Snd.
    MOV		RCX,&i[RBP] //You can clobber RAX,RBX,RCX,RDX.
			//You better preserve the rest.
@@05:	PUSH	RCX

		//U0 Snd(I8 ona);
    MOV		RAX,RCX	//ona=loop*10+50
    IMUL2	RAX,10 //TempleOS uses nonstandard opcodes
		//to avoid multiple form of the same one.
		//See ::/Compiler/OpCodes.DD.
    ADD		RAX,40
    PUSH	RAX
    CALL	Snd

    MOV		RCX,cnts.time_stamp_freq>>3 //JIT Const.  Simple delay loop
@@10:	LOOP	@@10

    POP		RCX
    LOOP	@@05
  }
  Snd;
  return i;
}

"Beeps:%d\n",AsmAndC1;
```

## 15.10 Asm with putdec

From `Demo/Asm/PutDec.HC`:
```
asm {
PUT_DEC_U64::
//RAX is number to print in decimal.
//Preserves all regs.
	PUSH	RBP
	MOV	RBP,RSP
	SUB	RSP,24		//24 char buffer on stack

//Save regs which C code is free to clobber.  We don't have to for C callers,
//but this function will be nice for ASM callers if it saves all regs.
	PUSH_C_REGS

	PUSH	RSI	      //See REGG_LOCAL_VARS&REGG_LOCAL_NON_PTR_VARS
	LEA	RSI,-1[RBP]	//Load addr of end of buffer.
				//We picked RSI because of PUT_STR
				//We'll move bwd
	MOV	U8 [RSI],0	//Terminator

	TEST	RAX,RAX		//Special case -- zero
	JNZ	@@05
	DEC	RSI
	MOV	U8 [RSI],'0'
	JMP	@@15

@@05:	MOV	RBX,10		//Divides by 10

@@10:	XOR	RDX,RDX
	DIV	RBX		//RAX=(RDX:RAX)/RBX with remainder in RDX
	ADD	RDX,'0'
	DEC	RSI
	MOV	U8 [RSI],DL
	TEST	RAX,RAX
	JNZ	@@10

@@15:	CALL	PUT_STR
	POP	RSI
	POP_C_REGS
	LEAVE
	RET

_DO_IT::	//The convention is C-callable routines have underscores.
	MOV	RAX,122333221
	CALL	PUT_DEC_U64
	MOV	RAX,'\n'
	CALL	PUT_CHARS
	RET
}

Call(_DO_IT);
```

## 15.11 Directives

From `Demo/Directives.HC`:
```
U0 Directives()
{
  "Date\t:%s\n",__DATE__;
  "Time\t:%s\n",__TIME__;
  "File\t:%s\n",__FILE__;
  "Dir\t:%s\n",__DIR__;
  "Line\t:%d\n",__LINE__;
  "CmdLine\t:%d\n",__CMD_LINE__;
  "Inst1\t:%P:%08X\n",$$,$$;
  "Inst2\t:%P:%08X\n",$$,$$;
}

Directives;
```

## 15.12 Prompt

From `Demo/Prompt.HC`:
```
U0 PromptDemo()
{
  F64 d;
  I64 i;
  U8 *name;
  CDate cdt;

  "\n\nNow prompting from the cmd line.\n\n"
	"$$GREEN$$<ENTER>$$FG$$ keeps default.\n\n";

  i=GetI64("Enter int expression(%d):",123);
  "Int=%d\n",i;

  d=GetF64("Enter float expression(%12g):",1.2e3);
  "Float=%e\n",d;

  name=GetStr("Name (%s):","John");
  "Name:%s\n",name;
  Free(name);

  cdt=GetDate("Date (%D):",Now);
  "Date=%D\n",cdt;
}

PromptDemo;
```

## 15.13 Time

From `Demo/TimeIns.HC`:
```
#define SAMPLE_SIZE	10000000

U0 TimeIns()
{
  I64 i,start,end,overhead_time,test_time;
  F64 d=5.0;

  //Measure Loop Overhead
  start=GetTSC;
  for (i=0;i<SAMPLE_SIZE;i++);
  end=GetTSC;
  overhead_time=end-start;
  "\nOverhead Cycles:%12.6f\n",ToF64(overhead_time)/SAMPLE_SIZE;

  start=GetTSC;
  for (i=0;i<SAMPLE_SIZE;i++) {
    #exe {PassTrace(0b10000000000);};
//Time these insts
    d*=1.00001;
    #exe {PassTrace(0);};
  }
  end=GetTSC;
  test_time=end-start;

  "Measured Cycles:%12.6f\n",ToF64(test_time-overhead_time)/SAMPLE_SIZE;
}

TimeIns;
TimeIns;
TimeIns;
```

## 15.14 DateTime

From `Demo/DateTime.HC`:
```
"\n\n%D %T\n\n\n",Now,Now;

CDateStruct ds;
Date2Struct(&ds,Now+local_time_offset);

"Hour:%02d Minute:%02d Second:%02d\n\n\n",ds.hour,ds.min,ds.sec;

"Day Name:%03tZ\n\n\n",ds.day_of_week,"ST_DAYS_OF_WEEK";

"Month Name:%03tZ\n\n\n",ds.mon-1,"ST_MONTHS";
```

- `%D` — date format (e.g. "2020-02-24").
- `%T` — time format (e.g. "14:30:45").
- `Now` — current time (a `CDate`).
- `local_time_offset` — timezone offset (in CDATE_FREQ units; `CDATE_FREQ=49710` Hz).
- `CDateStruct` — a struct with `hour`, `min`, `sec`, `day_of_week`, `mon` fields.
- `Date2Struct()` — converts a `CDate` to a `CDateStruct`.
- `%03tZ` — **resolved (source-derived)**: `%Z` = `DefineSub(index, define_name)` —
  looks up entry *index* in the NUL-separated define-string *define_name*
  (`Kernel/StrPrint.HC`:379–384). The `t` flag sets `PRTF_TRUNCATE` (:283–285);
  `OutStr()` truncates the result to the field width (:27–28). So `%03tZ` prints
  the table entry truncated to 3 characters. `%z` (:373–378) is the same for
  literal `\0`-separated lists via `LstSub()`.

## 15.15 Once

From `Demo/OnceDemo.HC`:
```
U0 OnceDemo()
{//Set code to execute next reboot.
  Once("Beep;");
  Once("Dir;"); //You can issue multiple and they get queued.
  "Reboot ";
  if (YorN)
    BootRAM;
}

OnceDemo;
```

- `Once()` — queues a HolyC command to execute on next reboot.
- `BootRAM` — reboots from RAM.
- There is a variant `AOnce()` for the Adam task.
