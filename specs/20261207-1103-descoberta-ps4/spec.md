# Descoberta do PS4 na rede

Status: concluída · Criada: 2026-12-07 11:03 (-03:00)
Parte da [v1](../20261206-1732-pkg2ps4-v1/spec.md) · Pesquisa de apoio: [research.md](../20261206-1732-pkg2ps4-v1/research.md)

## O quê e por quê
Digitar o IP do console é chato, e o IP muda (DHCP, Wi-Fi × cabo). O PC procura o PS4 pelo
protocolo de descoberta do próprio sistema (UDP 987), o usuário escolhe na lista, e o servidor
acompanha o console pelo `host-id` quando ele aparece em outro IP.

## Critérios de aceite
- "Procurar PS4" lista nome, IP, firmware e estado (ligado / em repouso); o usuário escolhe.
- Sem IP salvo, a página procura sozinha uma vez e oferece "Usar este".
- Console salvo que reaparece em outro IP é seguido sozinho.
- O campo manual do IP continua valendo.

## Decisões
- 2026-12-07 (T054): **descoberta do PS4 pela rede** (protocolo do sistema, UDP 987; research §17):
  - `ps4::discovery`: `SRCH` em broadcast por **cada placa IPv4 ligada** do PC (socket no IP dela, para
    o broadcast da sub-rede e 255.255.255.255), dois envios, 1,5 s de espera. Só `host-type:PS4`;
    `200` = ligado, `620` = em repouso; firmware de `system-version` (`11008001` → 11.00). CLI:
    `pkg2ps4 discover [--json]`;
  - o pedido sai da porta fixa **12987/udp** (ocupada: uma qualquer). O PS4 responde de uma porta
    qualquer, não da 987, então firewall com estado (ufw/firewalld no Linux) descarta a resposta mesmo
    a pedido direto; com a porta fixa dá para liberar (`sudo ufw allow 12987/udp`). A mensagem de
    "nenhum PS4" diz isso. O firewall do Windows deixa passar. Varredura da sub-rede endereço a
    endereço foi tentada e descartada (não resolve o firewall);
  - página: botão **Procurar PS4** no painel PS4 das Configurações, lista com nome, IP, FW, Ligado/Em
    repouso e **Usar este** (ou "Em uso"). Sem IP salvo, a página procura sozinha uma vez ao abrir; a
    faixa do topo mostra "PS4 encontrado na rede: NOME (IP)" com **Usar este** (vários: manda às
    Configurações). Buscar nunca escolhe sozinho. Campo do IP continua valendo;
  - configurações guardam `ps4_host_id` e `ps4_name` junto do IP (escolha na lista grava os dois; IP
    novo digitado apaga; mesmo IP digitado mantém). Toda busca aprende `host-id`/nome do console que
    está no IP salvo (vale para IP digitado);
  - **acompanhamento do IP** (`server::discovery::run_tracker`): uma busca ao abrir o `serve` e outra
    sempre que o worker (`ensure_ready` falhou) ou a varredura (FTP não conectou) avisam que o console
    não respondeu, no máximo uma por minuto. Se o console salvo aparece em outro IP, o IP é trocado
    sozinho (log `console … mudou de IP`) e o instalado é relido. "Mesmo console": mesmo `host-id`; sem
    ele, o **único** com o mesmo nome (dois com o mesmo nome: não adivinha). Conferido com IP errado
    salvo (.201 → .200);
  - `host-id` **não** é o MAC do Wi-Fi: o ARP do .200 dá `e8:d8:19:a4:f0:91` e o `host-id` é
    `2CCC44563FEE` (prefixo Sony). Deve ser o MAC do cabo ou um ID fixo do console, então
    provavelmente não muda entre Wi-Fi e cabo; não conferido (o nome cobre o caso de mudar).
