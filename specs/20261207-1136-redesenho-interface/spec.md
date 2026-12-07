# Redesenho da interface

Status: concluída · Criada: 2026-12-07 11:36 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Depois de usar a interface da v1 (abas e caixas de seleção), o usuário pediu outra organização:
menu lateral, sem aba Fila (progresso e ações na própria Biblioteca), botões Instalar tudo / Instalar
por arquivo com regras de bloqueio, e a fila sem o mesmo arquivo duas vezes.

## Critérios de aceite
- Progresso e ações de cada item na Biblioteca; filtro Instalando mostra o que vai e o que espera.
- Instalar bloqueado mostra o motivo (também no celular).
- O mesmo arquivo mandado de novo é ignorado, ou volta pelo "tentar de novo" se tinha falhado.

## Decisões
- 2026-12-07: o mesmo arquivo não entra duas vezes na fila (o usuário reenviou a DLC que falhou e ela
  duplicou): esperando ou instalando → ignorado; falho ou cancelado → volta pelo retry do mesmo item.
- 2026-12-07: redesenho da interface (T055), pedido do usuário depois de usar:
  - menu lateral no lugar das abas de cima; **sem a aba Fila**: o progresso e as ações de cada item ficam
    na própria Biblioteca, e um filtro **Instalando** mostra o que está sendo enviado ou esperando a vez;
  - sem caixas de seleção: botão grande **Instalar tudo** (por jogo e no topo da lista, para o que
    estiver filtrado) e um botão **Instalar** menor em cada item, acinzentado (com o motivo na dica)
    quando o jogo base não está instalado nem na fila, quando a versão instalada é igual ou mais nova, ou
    quando o tipo não é instalável ainda (DLC só licença; bloqueio retirado no T035). O que já está instalado no console não
    pode ser reenviado;
  - patches do PS4 são cumulativos (o 1.02 já traz o 1.01), então não há trava por "patch anterior";
    entre vários patches do mesmo jogo, "Instalar tudo" manda só o mais novo;
  - no bloco do jogo: título primeiro, selos de tipo (Jogo, Atualização, DLC) à direita; a versão
    instalada vira uma etiqueta ao lado do título junto com o Title ID (some o "Atualiza · instalada
    vX");
  - estilo do design system CapturaX do usuário (tons de superfície sem bordas, sombra `shadow-raised`,
    Inter, cantos de 16 px, textos curtos), com **azul PlayStation** como destaque no lugar do laranja e
    **só tema escuro**;
  - pt-BR e inglês: segue o idioma do navegador, com troca nas Configurações (guardada no navegador).
- 2026-12-07 (T055): como ficou o redesenho:
  - `POST /api/jobs` usa `Queue::enqueue`: o mesmo arquivo esperando ou em andamento é **ignorado**
    (volta em `ignored`); falho ou cancelado volta pelo retry do mesmo item (`retried`); só concluído
    gera item novo (`added`). `Queue::add` continua recusando duplicado (uso interno e testes);
  - menu lateral com Biblioteca, No PS4 e Configurações; embaixo, a ligação com o servidor e o IP do
    PS4; acima disso, um cartão com o que está instalando (título, % , velocidade, quantos esperam e
    quantos falharam) que abre o filtro **Instalando**. O endereço antigo `#fila` cai nesse filtro;
  - cada linha da Biblioteca mostra o selo (Não instalado, Instalado, Atualiza vX, Mais nova no PS4, Sem
    jogo base, Só licença) ou, com item na fila, o estado, a barra e as ações (Pausar, Retomar,
    Cancelar, Tirar, Tentar de novo). Item concluído some da linha (o selo Instalado já diz). Item da
    fila cujo arquivo saiu da biblioteca aparece no filtro Instalando e em Todos;
  - Instalar acinzentado continua clicável: mostra o motivo num aviso (dica não aparece no celular).
    Bloqueios: já instalado nesta versão, versão mais nova no PS4, DLC só licença (até o T035), sem jogo base (a não
    ser que o jogo base vá no mesmo "Instalar tudo"). Sem leitura do console, nada é bloqueado;
  - "Instalar tudo" do grupo aparece com 2 ou mais PKGs a mandar; o do topo pede confirmação quando são
    vários e some no filtro Instalando, onde fica "Limpar terminados";
  - o progresso que chega a cada segundo só atualiza número e barra (não redesenha a lista);
  - fonte Inter se estiver instalada, senão Segoe UI/sistema: a Inter não foi embutida (876 KB);
  - celular: o menu vira uma faixa no topo e as ações de cada linha descem para baixo do nome.
