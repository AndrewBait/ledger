# Ensaio de concorrência — 17 de dezembro de 2026

[Voltar ao Ledger](README.md) · [Protocolo](TESTES.md)

## Resultado contábil

Em cada rodada de 10.000 decisões, 1.000 transferências de R$ 1 foram aprovadas e 9.000 recusadas por saldo insuficiente. O diário contém 2.000 lançamentos fora da abertura e a outbox contém 1.000 eventos únicos. O menor saldo das carteiras de cliente foi zero. A reconciliação terminou sem divergências.

A primeira verificação lançou 10.000 tarefas Tokio simultaneamente por uma barreira, com oito conexões SQLx. A execução direta da camada de serviço terminou em 2,414 segundos. O ensaio HTTP separado manteve até 64 clientes ativos com conexões persistentes.

## Comparação por HTTP

Apple M3, macOS 26.7.4, Rust 1.100.1, perfil debug sem símbolos, SQLx 0.9.1, PostgreSQL 17.12, servidor e gerador Python na mesma máquina. Cada origem começou com R$ 1.000 divididos pelo número de pares. Os destinos começaram zerados. Um único processo Ledger, oito conexões de banco e publicador desativado para isolar as transações.

| Pares de contas | Duração | Decisões/s | p50 | p95 | p99 | Pico CPU* | Pico RSS* |
|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | 2,951 s | 3.388,80 | 14,48 ms | 43,36 ms | 60,01 ms | 168,3% | 17.216 KiB |
| 8 | 1,825 s | 5.479,48 | 10,34 ms | 17,27 ms | 30,09 ms | 357,8% | 17.200 KiB |

\* Amostras do processo Ledger por ps a cada aproximadamente 100 ms. Uma CPU lógica corresponde a 100%. Banco e gerador ficam fora do RSS. A duração inclui o intervalo até a última verificação do gerador.

| Tempo até adquirir e ler as contas sob lock | 1 par | 8 pares |
|---|---:|---:|
| ≤ 1 ms | 426 | 9.899 |
| > 1 e ≤ 5 ms | 9.217 | 98 |
| > 5 e ≤ 20 ms | 342 | 3 |
| > 20 e ≤ 100 ms | 15 | 0 |
| > 100 ms | 0 | 0 |

O custo medido inclui a consulta SQL e a espera. A queda de latência ao distribuir os pares é consistente com menor contenção. A taxa inclui as recusas de negócio, portanto não mede transferências aprovadas por segundo. Estas são amostras locais curtas, sem aquecimento dedicado ou repetição estatística. Não permitem prever o desempenho de uma VPS.

## Reprodução

Executar os [comandos de verificação](README.md). Usar a variável LEDGER_RESULTS com um caminho de saída para salvar o JSON de uma rodada. O script não envia requisições a serviços remotos. As asserções verificam o diário separadamente da resposta HTTP.

[Dados de 1 par](qa/results/pairs-1.json.gz) · [Dados de 8 pares](qa/results/pairs-8.json.gz)

Cada item em records é uma lista contendo número da operação, latência HTTP em milissegundos, status HTTP e motivo de falha ou null. Cada item em samples contém percentual de CPU e RSS em KiB.
