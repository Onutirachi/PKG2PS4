#pragma once

// Log em arquivo no console (/data/pkg2ps4-payload.log), lido pelo PC via FTP do GoldHEN.
// Cada linha abre, grava e fecha o arquivo: sobrevive se o processo cair logo depois.

#define LOG_PATH "/data/pkg2ps4-payload.log"
#define LOG_MAX_BYTES (512 * 1024)

// Zera o log se ele passou do limite. Chamar ao carregar.
void log_rotate(void);
void log_write(const char *line, int len);

#define LOG(...)                                                        \
  do {                                                                  \
    char log_buf_[384];                                                 \
    int log_len_ = snprintf(log_buf_, sizeof(log_buf_) - 1, __VA_ARGS__); \
    if (log_len_ > (int)sizeof(log_buf_) - 2) log_len_ = sizeof(log_buf_) - 2; \
    if (log_len_ >= 0) {                                                \
      log_buf_[log_len_++] = '\n';                                      \
      log_write(log_buf_, log_len_);                                    \
    }                                                                   \
  } while (0)
