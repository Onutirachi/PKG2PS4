#include "ps4.h"

#include "json.h"

static const char *skip_ws(const char *p) {
  while (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') p++;
  return p;
}

// Pula uma string JSON começando em '"'. Retorna o ponteiro após a aspa final ou NULL.
static const char *skip_string(const char *p) {
  p++;
  while (*p && *p != '"') {
    if (*p == '\\') {
      p++;
      if (!*p) return NULL;
    }
    p++;
  }
  return *p == '"' ? p + 1 : NULL;
}

// Pula um valor qualquer (string, número, literal, objeto, array).
static const char *skip_value(const char *p) {
  p = skip_ws(p);
  if (*p == '"') return skip_string(p);
  if (*p == '{' || *p == '[') {
    int depth = 0;
    while (*p) {
      if (*p == '"') {
        p = skip_string(p);
        if (!p) return NULL;
        continue;
      }
      if (*p == '{' || *p == '[') depth++;
      if (*p == '}' || *p == ']') {
        depth--;
        if (depth == 0) return p + 1;
      }
      p++;
    }
    return NULL;
  }
  while (*p && *p != ',' && *p != '}' && *p != ']' && *p != ' ' && *p != '\r' && *p != '\n' && *p != '\t') p++;
  return p;
}

// Acha o valor do campo `key` no objeto de primeiro nível. Retorna ponteiro para o valor ou NULL.
static const char *find_value(const char *json, const char *key) {
  const char *p = skip_ws(json);
  if (*p != '{') return NULL;
  p++;
  int key_len = (int)strlen(key);
  for (;;) {
    p = skip_ws(p);
    if (*p == '}') return NULL;
    if (*p != '"') return NULL;
    const char *k = p + 1;
    const char *end = skip_string(p);
    if (!end) return NULL;
    int match = (end - 1 - k) == key_len && memcmp(k, key, key_len) == 0;
    p = skip_ws(end);
    if (*p != ':') return NULL;
    p = skip_ws(p + 1);
    if (match) return p;
    p = skip_value(p);
    if (!p) return NULL;
    p = skip_ws(p);
    if (*p == ',') {
      p++;
      continue;
    }
    return NULL;
  }
}

static int hex_digit(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

int json_get_string(const char *json, const char *key, char *out, int out_size) {
  const char *p = find_value(json, key);
  if (!p) return 0;
  if (*p != '"') return -1;
  p++;
  int n = 0;
  while (*p && *p != '"') {
    unsigned int c = (unsigned char)*p++;
    if (c == '\\') {
      char e = *p++;
      switch (e) {
        case '"': c = '"'; break;
        case '\\': c = '\\'; break;
        case '/': c = '/'; break;
        case 'b': c = '\b'; break;
        case 'f': c = '\f'; break;
        case 'n': c = '\n'; break;
        case 'r': c = '\r'; break;
        case 't': c = '\t'; break;
        case 'u': {
          int v = 0;
          for (int i = 0; i < 4; i++) {
            int h = hex_digit(p[i]);
            if (h < 0) return -1;
            v = v * 16 + h;
          }
          p += 4;
          // codifica em UTF-8 (sem pares substitutos: o PC envia UTF-8 cru)
          if (v < 0x80) {
            c = v;
          } else if (v < 0x800) {
            if (n + 2 >= out_size) return -1;
            out[n++] = (char)(0xC0 | (v >> 6));
            c = 0x80 | (v & 0x3F);
          } else {
            if (n + 3 >= out_size) return -1;
            out[n++] = (char)(0xE0 | (v >> 12));
            out[n++] = (char)(0x80 | ((v >> 6) & 0x3F));
            c = 0x80 | (v & 0x3F);
          }
          break;
        }
        default: return -1;
      }
    }
    if (n + 1 >= out_size) return -1;
    out[n++] = (char)c;
  }
  if (*p != '"') return -1;
  out[n] = 0;
  return 1;
}

int json_get_long(const char *json, const char *key, long *out) {
  const char *p = find_value(json, key);
  if (!p) return 0;
  int neg = 0;
  if (*p == '-') {
    neg = 1;
    p++;
  }
  if (*p < '0' || *p > '9') return -1;
  long v = 0;
  while (*p >= '0' && *p <= '9') {
    v = v * 10 + (*p - '0');
    p++;
  }
  *out = neg ? -v : v;
  return 1;
}

int json_get_bool(const char *json, const char *key, int *out) {
  const char *p = find_value(json, key);
  if (!p) return 0;
  if (strncmp(p, "true", 4) == 0) {
    *out = 1;
    return 1;
  }
  if (strncmp(p, "false", 5) == 0) {
    *out = 0;
    return 1;
  }
  return -1;
}

int json_escape(const char *in, char *out, int out_size) {
  static const char hex[] = "0123456789abcdef";
  int n = 0;
  for (; *in; in++) {
    unsigned char c = (unsigned char)*in;
    const char *rep = NULL;
    char buf[7];
    switch (c) {
      case '"': rep = "\\\""; break;
      case '\\': rep = "\\\\"; break;
      case '\n': rep = "\\n"; break;
      case '\r': rep = "\\r"; break;
      case '\t': rep = "\\t"; break;
      default:
        if (c < 0x20) {
          buf[0] = '\\'; buf[1] = 'u'; buf[2] = '0'; buf[3] = '0';
          buf[4] = hex[c >> 4]; buf[5] = hex[c & 15]; buf[6] = 0;
          rep = buf;
        }
    }
    if (rep) {
      int len = (int)strlen(rep);
      if (n + len >= out_size) return -1;
      memcpy(out + n, rep, len);
      n += len;
    } else {
      if (n + 1 >= out_size) return -1;
      out[n++] = (char)c;
    }
  }
  out[n] = 0;
  return n;
}
