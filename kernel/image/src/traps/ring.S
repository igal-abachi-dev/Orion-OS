.section .text,"ax"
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
    .irp reg,r15,r14,r13,r12,r11,r10,r9,r8,rbp,rdi,rsi,rdx,rcx,rbx,rax
    pop \reg
    .endr
    add rsp,16
    swapgs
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
    .irp reg,rdi,r15,r14,r13,r12,rbp,rbx
    pop \reg
    .endr
    ret
