.section .rodata,"a"
.balign 16
.global qz_context_probe
qz_context_probe:
    # Fresh state, including reuse of a previously occupied thread slot.
    test r15,r15
    jnz 9f
    test rbx,rbx
    jnz 9f
    cmp qword ptr fs:[0],0
    jne 9f
    mov ecx,512
3:
    cmp qword ptr [rsi+rcx*8-8],0
    jne 9f
    cmp qword ptr [rsp+rcx*8-4104],0
    jne 9f
    loop 3b
    fxsave64 [rsi+512]
    cmp word ptr [rsi+512],0x37f
    jne 9f
    cmp dword ptr [rsi+536],0x1f80
    jne 9f
    cmp byte ptr [rsi+516],0
    jne 9f
    mov ecx,48
1:
    cmp qword ptr [rsi+536+rcx*8],0
    jne 9f
    loop 1b
    vextractf128 xmm1,ymm15,1
    movq rax,xmm1
    test rax,rax
    jnz 9f
    xor r14d,r14d
    cmp edi,17
    jne 4f
    mov r14d,0x2b
4:
    mov ds,r14w
    mov es,r14w
    mov r15,rdi
    mov [rsp-8],rdi
    mov qword ptr fs:[0],rdi
    fild dword ptr [rsi]
    vmovq xmm0,rdi
    vinsertf128 ymm15,ymm0,xmm0,1
    xor ebx,ebx
2:
    mov ax,ds
    cmp ax,r14w
    jne 9f
    mov ax,es
    cmp ax,r14w
    jne 9f
    cmp [rsp-8],rdi
    jne 9f
    cmp r15,rdi
    jne 9f
    cmp qword ptr fs:[0],rdi
    jne 9f
    fist dword ptr [rsi+8]
    cmp dword ptr [rsi+8],edi
    jne 9f
    vmovq rax,xmm15
    cmp rax,rdi
    jne 9f
    vextractf128 xmm1,ymm15,1
    vmovq rax,xmm1
    cmp rax,rdi
    jne 9f
    inc ebx
    int3
    jmp 2b
9:
    ud2
    .fill 384-(.-qz_context_probe),1,0xcc
.text
