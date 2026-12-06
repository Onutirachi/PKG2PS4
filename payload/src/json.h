#pragma once

// JSON mínimo: lê campos de primeiro nível de um objeto e escapa texto para respostas.
// Suficiente para as requisições do PC (objetos planos).

// Copia o texto do campo `key` para `out`. Retorna 1 se achou, 0 se não existe, -1 se inválido/longo.
int json_get_string(const char *json, const char *key, char *out, int out_size);
// Lê um inteiro (com sinal). Retorna 1/0/-1 como acima.
int json_get_long(const char *json, const char *key, long *out);
// Lê true/false. Retorna 1/0/-1 como acima.
int json_get_bool(const char *json, const char *key, int *out);
// Escapa `in` para dentro de aspas JSON. Retorna o tamanho escrito ou -1 se não couber.
int json_escape(const char *in, char *out, int out_size);
