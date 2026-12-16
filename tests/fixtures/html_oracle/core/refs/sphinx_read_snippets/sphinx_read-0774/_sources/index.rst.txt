.. code-block:: c

   #include <stdio.h>
   #include "local.h" /* trailing comment */
   # include <stdint.h> // spaced directive
   #define MAX(a, b) ((a) > (b) ? (a) : (b))
   #define LONG_MACRO(x) \
       do { (x)++; } while (0)
   #define RATIO 3 / 4 /* inline */ + 1
   #define ONE 1 // one
   #if 0
   dead code
   #if NESTED
   still dead
   #endif
   #else
   int alive;
   #endif
     #if 0
   indented dead code
   #endif
     #pragma once

   /* A multi-line
      comment. */
   struct point { int x; double y; };
   union [[maybe_unused]] number { int i; float f; };
   struct { int anonymous; } instance;
   enum color { RED, GREEN = 2 };
   typedef unsigned long size_type;
   static const char *names[] = { "a\tb", "c\\d", "\x41\101\u00e9 é", L"wide", u8"utf" };
   extern int printf(const char *fmt, ...);
   [[nodiscard]] int checked(void);
   [[deprecated("use g()"), gnu::unused]] void old(void);
   [[gnu::aligned((8))]] int aligned;
   __int64 big; __m128 vec; __declspec(dllexport) int exported;
   _Noreturn void stop(void);
   _Bool flag; _Complex double z;

   static inline int
   helper(int value /* in */, char **out)
   {
       return value;
   }

   int main(int argc, char **argv)
   {
       // a line comment
       size_t n = sizeof(struct point);
       uint8_t byte = 0xFFu;
       atomic_int counter; pid_t pid;
       int oct = 0755, bin = 0b1010, dec = 1'000'000, neg = -42L;
       float f1 = 1.5f, f2 = 1e-3, f3 = .5, f4 = 0x1.8p3, f5 = 2.f;
       char c = 'a', nl = '\n', hex = '\x7f', wide = L'w';
       bool ok = true;
       void *p = NULL;
       char *s = "line one \
   line two";
       switch (argc) {
       case 1:
           break;
       case RED:
       case MAX(1, 2):
           goto done;
       default:
           return -1;
       }
       for (int i = 0; i < argc; ++i) {
           if (argv[i] != NULL && *argv[i]) {
               printf("%s: %d\n", argv[i], i);
           } else {
               continue;
           }
       }
   done:
       return ok ? 0 : ~n;
   }

A block that leaves a string and a comment open:

.. code-block:: c

   int odd = (struct >) 0;
   char *stray = "a \q b";
   char *broken = "no closing quote
   int after = 1; \
   int joined;
   /* open until the end
      of the block
