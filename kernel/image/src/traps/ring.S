.section .text,"ax"
# Only clobber caller-saved registers while user words are in the frame.
.macro predictor
    test byte ptr [rip + {policy}],1
    jz 7f
    mov ecx,0x49
    mov eax,1
    xor edx,edx
    wrmsr
7:
    lfence
.endm
.macro leave_kernel
    predictor
    test byte ptr [rip + {policy}],2
    jz 8f
    verw word ptr [rip + {selector}]
8:
.endm
.global qz_enter
qz_enter:
    .irp reg,rbx,rbp,r12,r13,r14,r15,rdi
    push \reg
    .endr
    mov gs:[0],rsp
    mov [rip + {tss} + 4],rsp
    mov rsi,rdi
    sub rsp,176
    mov rdi,rsp
    mov ecx,22
    cld
    rep movsq
    leave_kernel
    .irp reg,r15,r14,r13,r12,r11,r10,r9,r8,rbp,rdi,rsi,rdx,rcx,rbx,rax
    pop \reg
    .endr
    add rsp,16
    swapgs
    lfence
    iretq

.global qz_syscall
qz_syscall:
    swapgs
    lfence
    mov gs:[8],rsp
    mov rsp,gs:[0]
    push 0x2b
    push qword ptr gs:[8]
    push r11
    push 0x33
    push rcx
    push 0
    push 256
    .irp reg,rax,rbx,rcx,rdx,rsi,rdi,rbp,r8,r9,r10,r11,r12,r13,r14,r15
    push \reg
    .endr
    jmp qz_save

.global qz_user_trap
qz_user_trap:
    swapgs
    lfence
qz_save:
    cld
    mov rsi,rsp
    mov rsp,gs:[0]
    mov rdi,[rsp]
    mov ecx,22
    rep movsq
    predictor
    .irp reg,rdi,r15,r14,r13,r12,rbp,rbx
    pop \reg
    .endr
    ret
.if {lab}
.global qz_sample
qz_sample:
    lfence
    rdtsc
    shl rdx,32
    or rax,rdx
    mov r8,rax
    lfence
    mov r9d,64
6:
    leave_kernel
    predictor
    dec r9d
    jnz 6b
    lfence
    rdtsc
    shl rdx,32
    or rax,rdx
    sub rax,r8
    ret
.endif
