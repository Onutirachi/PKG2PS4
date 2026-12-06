# Payload do PKG2PS4 para o BinLoader do GoldHEN.
# Compila no Linux (gcc + binutils). Use ./build.sh, que prepara o SDK.

PS4SDK  ?= build/sdk
LIBPS4  := $(PS4SDK)/libPS4
VERSION ?= 0.0.0-dev

CC      := gcc
OBJCOPY := objcopy

# Flags do SDK + desligar proteções que o gcc moderno liga por padrão e que não existem no PS4.
HARDEN_OFF := -fno-stack-protector -fcf-protection=none -fno-stack-clash-protection \
              -fno-asynchronous-unwind-tables -fno-unwind-tables
CFLAGS  := -I$(LIBPS4)/include -Isrc -Os -std=c11 -ffunction-sections -fdata-sections \
           -fno-builtin -nostartfiles -nostdlib -Wall -Wextra -Wno-unused-parameter \
           -masm=intel -march=btver2 -mtune=btver2 -m64 -mabi=sysv -mcmodel=small -fpie -fPIC \
           $(HARDEN_OFF) -DPAYLOAD_VERSION='"$(VERSION)"'
LDFLAGS := -T $(LIBPS4)/linker.x -nostartfiles -nostdlib -fPIC -fpie -Wl,--build-id=none \
           -Wl,--gc-sections -L$(LIBPS4)

SRCS := $(wildcard src/*.c)
OBJS := $(patsubst src/%.c,build/obj/%.o,$(SRCS))

build/pkg2ps4-payload.bin: build/pkg2ps4-payload.elf
	$(OBJCOPY) -O binary $< $@

build/pkg2ps4-payload.elf: $(LIBPS4)/crt0.s $(OBJS) $(LIBPS4)/libPS4.a
	$(CC) $(LIBPS4)/crt0.s $(OBJS) -o $@ $(CFLAGS) $(LDFLAGS) -lPS4

build/obj/%.o: src/%.c $(wildcard src/*.h)
	@mkdir -p build/obj
	$(CC) -c -o $@ $< $(CFLAGS)

.PHONY: clean
clean:
	rm -rf build/obj build/pkg2ps4-payload.elf build/pkg2ps4-payload.bin
