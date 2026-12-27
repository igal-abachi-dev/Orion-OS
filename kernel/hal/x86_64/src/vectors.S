.section .text
.irp n,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,48,255
qz_vec_\n:
.if (\n != 8) && (\n != 10) && (\n != 11) && (\n != 12) && (\n != 13) && (\n != 14) && (\n != 17) && (\n != 21) && (\n != 29) && (\n != 30)
    push 0
.endif
    push \n
    jmp qz_common
.endr

qz_common:
    cld
    # Clear AC on every entry, including NMI inside a bounded copy.
    # IRET restores the interrupted flags from the hardware frame.
    pushfq
    and qword ptr [rsp], -262145
    popfq
    .irp reg,rax,rbx,rcx,rdx,rsi,rdi,rbp,r8,r9,r10,r11,r12,r13,r14,r15
    push \reg
    .endr
    cmp qword ptr [rsp + 120],48
    jne .Lsource
    # Timestamp before the entry barrier and extended-state save. Timer
    # interrupts have no hardware error word. Use the synthetic slot.
    lfence
    rdtsc
    shl rdx,32
    or rax,rdx
    mov [rsp + 128],rax
.Lsource:
    test byte ptr [rsp + 144],3
    jz .Lkernel
    # Keep fatal IST vectors on their emergency stacks even from CPL3.
    # They cannot resume as ordinary process-local fault reports.
    cmp qword ptr [rsp + 120],2
    je .Lfatal_user
    cmp qword ptr [rsp + 120],8
    je .Lfatal_user
    cmp qword ptr [rsp + 120],18
    jne qz_user_trap
.Lfatal_user:
    swapgs
    lfence
    jmp .Ldispatch
.Lkernel:
    # A user-origin spurious vector still requires a checked return.
    cmp qword ptr [rsp + 120],255
    je .Lrestore
    # Only a supervisor data #PF at our exact REP may recover. r8..r9
    # bounds the user operand. Check the live cursor and access direction
    # too, so a kernel-side fault still follows the ordinary fatal path.
    cmp qword ptr [rsp + 120],14
    jne .Ldispatch
    lea rax,[rip + .Lcopy]
    cmp [rsp + 136],rax
    jne .Ldispatch
    cmp qword ptr [rsp + 128],3
    ja .Ldispatch
    mov rax,cr2
    cmp rax,r8
    jb .Ldispatch
    cmp rax,r9
    jae .Ldispatch
    test byte ptr [rsp + 128],2
    jnz .Lwrite
    cmp rax,rsi
    jne .Ldispatch
    jmp .Lrecover
.Lwrite:
    cmp rax,rdi
    jne .Ldispatch
.Lrecover:
    lea rax,[rip + .Lfailed]
    mov [rsp + 136],rax
    and qword ptr [rsp + 152],-262145
    jmp .Lrestore
.Ldispatch:
    mov r12, rsp
    mov rdi, [rsp + 120]
    mov rsi, [rsp + 128]
    mov rdx, [rsp + 136]
    and rsp, -16
    call {handler}
    mov rsp, r12
.Lrestore:
    .irp reg,r15,r14,r13,r12,r11,r10,r9,r8,rbp,rdi,rsi,rdx,rcx,rbx,rax
    pop \reg
    .endr
    add rsp, 16
    iretq

# SysV (dst, src, len, smap, user_start, user_end). No calls, and
# user access is enabled only around the faultable instruction.
.global qz_copy
qz_copy:
    # Do not start the user operand load ahead of the completed validation.
    lfence
    cld
    xchg rdx,rcx
    test rdx,rdx
    jz .Lcopy
    stac
.Lcopy:
    rep movsb
    test rdx,rdx
    jz .Ldone
    clac
.Ldone:
    xor eax,eax
    ret
.Lfailed:
    # IRET has already restored the original kernel flags with AC clear.
    mov eax,1
    ret

.section .data.rel.ro,"aw"
.balign 8
.global qz_vectors
qz_vectors:
.irp n,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,48,255
    .quad qz_vec_\n
.endr
