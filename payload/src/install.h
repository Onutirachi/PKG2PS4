#pragma once

// Instalação via serviço BGFT do sistema (o mesmo das instalações da PS Store).
// Todas as funções são seguras para chamar de várias threads (serializadas internamente).

#include "ps4.h"

// Progresso de uma tarefa (layout do sistema: não mudar).
typedef struct {
  uint32_t bits;
  int32_t error_result;
  uint64_t length;
  uint64_t transferred;
  uint64_t length_total;
  uint64_t transferred_total;
  uint32_t num_index;
  uint32_t num_total;
  uint32_t rest_sec;
  uint32_t rest_sec_total;
  int32_t preparing_percent;
  int32_t local_copy_percent;
} install_progress_t;

typedef struct {
  const char *url;           // URL do PKG (ou do manifesto JSON de PKG dividido)
  const char *content_id;    // ex.: UP0001-CUSA12345_00-XXXXXXXXXXXXXXXX
  const char *title;         // nome exibido em Notificações > Downloads
  const char *icon_path;     // caminho local do ícone no console, ou ""
  const char *package_type;  // PS4GD, PS4AC, PS4AL ou PS4DP
  int is_patch;              // 1 para atualização
  uint64_t size;             // tamanho total do PKG
} install_request_t;

// Cria a trava interna. Chamar uma vez, antes de iniciar as threads.
void install_setup(void);
// Prepara as bibliotecas do sistema. Retorna 0 ou um código de erro.
int install_init(void);
// Registra e inicia a tarefa. Retorna 0 e preenche *task_id, ou um código de erro do sistema.
int install_start(const install_request_t *req, int *task_id);
int install_progress(int task_id, install_progress_t *out);

typedef enum { TASK_PAUSE, TASK_RESUME, TASK_STOP, TASK_UNREGISTER } task_op_t;
int install_task_op(int task_id, task_op_t op);

// Jogo base instalado? Retorna 0 e preenche *exists (0/1) e *size (0 se desconhecido).
int install_app_exists(const char *title_id, int *exists, uint64_t *size);

// Código de erro "não encontrado"/"indisponível" usado quando uma função do sistema não existe.
#define INSTALL_ERR_NO_FUNC ((int)0x80020000 | 0x2D)  // ENXIO-like
#define INSTALL_ERR_INIT ((int)0x80020000 | 0x05)     // EIO-like
