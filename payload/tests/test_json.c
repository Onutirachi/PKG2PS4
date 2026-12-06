// Testes do json.c do payload, compilados e rodados no Linux (ver tests/run.sh).

#include "ps4.h"

#include "../src/json.h"

static int failures;

#define CHECK(cond)                                              \
  do {                                                           \
    if (!(cond)) {                                               \
      printf("FALHOU %s:%d: %s\n", __FILE__, __LINE__, #cond);   \
      failures++;                                                \
    }                                                            \
  } while (0)

static void test_strings(void) {
  char out[64];
  const char *j = "{ \"a\" : \"x\", \"url\":\"http:\\/\\/1.2.3.4:8080\\/pkg\\/a b.pkg\" ,\"n\":5}";
  CHECK(json_get_string(j, "a", out, sizeof(out)) == 1 && strcmp(out, "x") == 0);
  CHECK(json_get_string(j, "url", out, sizeof(out)) == 1 && strcmp(out, "http://1.2.3.4:8080/pkg/a b.pkg") == 0);
  CHECK(json_get_string(j, "falta", out, sizeof(out)) == 0);
  CHECK(json_get_string(j, "n", out, sizeof(out)) == -1);  // não é string
  CHECK(json_get_string(j, "url", out, 8) == -1);          // não cabe
}

static void test_escapes_and_unicode(void) {
  char out[64];
  const char *j = "{\"t\":\"Jogo \\\"X\\\" \\\\ \\u00e7\\u3042\\n\"}";
  CHECK(json_get_string(j, "t", out, sizeof(out)) == 1);
  CHECK(strcmp(out, "Jogo \"X\" \\ \xc3\xa7\xe3\x81\x82\n") == 0);
  // UTF-8 cru também passa
  const char *k = "{\"t\":\"A\xc3\xa7\xc3\xa3o\"}";
  CHECK(json_get_string(k, "t", out, sizeof(out)) == 1 && strcmp(out, "A\xc3\xa7\xc3\xa3o") == 0);
}

static void test_numbers_bools_nesting(void) {
  long v = 0;
  int b = -1;
  char out[16];
  const char *j = "{\"obj\":{\"task_id\":1,\"s\":\"}\"},\"arr\":[1,{\"x\":2}],\"task_id\":-42,"
                  "\"size\":44210000000,\"is_patch\":true,\"f\":false}";
  CHECK(json_get_long(j, "task_id", &v) == 1 && v == -42);  // ignora o task_id aninhado
  CHECK(json_get_long(j, "size", &v) == 1 && v == 44210000000L);
  CHECK(json_get_bool(j, "is_patch", &b) == 1 && b == 1);
  CHECK(json_get_bool(j, "f", &b) == 1 && b == 0);
  CHECK(json_get_long(j, "nada", &v) == 0);
  CHECK(json_get_string("[1,2]", "a", out, sizeof(out)) == 0);
  CHECK(json_get_string("{\"a\":", "a", out, sizeof(out)) == -1);
  CHECK(json_get_string("", "a", out, sizeof(out)) == 0);
}

static void test_escape(void) {
  char out[64];
  CHECK(json_escape("a\"b\\c\n\x01", out, sizeof(out)) > 0);
  CHECK(strcmp(out, "a\\\"b\\\\c\\n\\u0001") == 0);
  CHECK(json_escape("abcdef", out, 4) == -1);
}

int main(void) {
  test_strings();
  test_escapes_and_unicode();
  test_numbers_bools_nesting();
  test_escape();
  if (failures) {
    printf("%d falha(s)\n", failures);
    return 1;
  }
  printf("json: ok\n");
  return 0;
}
