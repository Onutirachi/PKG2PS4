# Tarefas — Direção visual “Manifesto de carga”

Legenda: `[PS4]` = precisa do console. Numeração única no projeto.

- [x] T058 Direção visual "Manifesto de carga" (spec, Decisões 2026-12-07 T058): tokens no `app.css`,
      IBM Plex embutida, logo do usuário, ícones nos botões, selo de tipo por arquivo, três situações.
      Conferido com cópia dos dados, IP falso e Edge headless (1440 px e 390 px, com transferência, fila
      e falha injetadas na página). Falta o usuário olhar na tela real.
- [x] T059 Ajustes do T058 (spec, Decisões 2026-12-07 T059): sem contorno/marcador lateral, faixa de
      envio no pé da página, modo demonstração `/?demo`, endereços em inglês, selo BASE, nome do jogo nunca
      de DLC, sem "fila" na tela, "Outros arquivos" (sem jogo base em lugar nenhum + ilegíveis), faixa
      sem sombra e só com envio/falha, barra de progresso grossa, DLC de outra edição pelo PARAM.SFO
      (`SERVICE_ID_ADDCONT_ADD_*`; testado com Spider-Man CUSA11995 + DLC CUSA11993). Conferido pelo `?demo` em Edge headless (cliques reais na página).
