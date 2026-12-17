# Ledger — consistência sob concorrência

[Apresentação](README.md) · [Testes](TESTES.md)

## Escopo e operações

**MVP.** Carteiras fictícias em BRL, transferências, extrato, idempotência e reconciliação. A interface mostra saldo disponível, reservado e contabilizado, com detalhe por lançamento. **Evolução.** Reservas, estornos integrais, outras moedas sem câmbio e exportação de eventos para o Relay.

| Rota proposta | Regra |
|---|---|
| `POST /v1/accounts` | Abrir uma carteira com saldo zero e moeda fixa. A carga inicial usa lançamento balanceado de teste. |
| `POST /v1/transfers` | Exigir origem, destino, moeda, valor mínimo inteiro positivo em `amount_minor` e `Idempotency-Key`. |
| `GET /v1/accounts/{id}/entries` | Extrato paginado por cursor estável, com vínculo à transação. |
| `POST /v1/holds` | Reservar apenas o disponível. Captura e liberação são finais e mutuamente exclusivas. |
| `POST /v1/transfers/{id}/reversals` | Criar transação inversa única caso o destino possua saldo disponível. |
| `GET /v1/reconciliation` | Comparar projeções e diário por conta e moeda em um snapshot consistente. |

## ADR L1 — Diário de partidas dobradas

Tipos Rust distintos para `AccountId`, `TransferId`, `Currency` e `Money`. Usar inteiros em unidades mínimas e aritmética verificada. Em BRL, 200 reais são 20.000 centavos. Rejeitar overflow, valor zero, contas iguais e moedas diferentes.

`accounts` mantém projeções de saldo. `transactions` agrupa `entries` assinadas. Para cada transferência, a origem recebe −20.000 e o destino +20.000. Assim A passa de 100.000 a 80.000 e B de 50.000 a 70.000. Exigir soma zero por transação e moeda antes do commit, com validação diferida no banco. A abertura usa contrapartida técnica separada das carteiras de cliente.

O papel da aplicação não altera nem exclui lançamentos históricos. Correções criam novos lançamentos. `available = posted − reserved` deve ser não negativo nas carteiras. Uma reserva reduz apenas o disponível. Na captura, baixar a reserva e contabilizar a transferência atomicamente. Na liberação, reduzir apenas a reserva.

## ADR L2 — Serializar o acesso às contas disputadas

1. Abrir transação em Read Committed. Registrar chave única por cliente e operação com resumo do pedido. Para repetição equivalente, devolver a decisão gravada. Conteúdo divergente retorna 409.
2. Bloquear as duas contas com `FOR UPDATE` em ordem crescente de ID em todos os caminhos de escrita. Revalidar titularidade, moeda e disponível sob lock.
3. Em saldo insuficiente, persistir a decisão de negócio sem lançamentos. Em sucesso, gravar transação, duas entradas, projeções, resultado idempotente e evento de outbox em um único commit.
4. Publicar o evento fora da transação. Em falha técnica antes do commit, reverter tudo. Em resposta perdida, consultar a mesma chave. Limitar repetições de conflitos transitórios.

Uma carteira muito disputada limita throughput porque as decisões sobre ela precisam de ordem. Medir espera por lock e comparar com transferências entre pares independentes. Uma nova regra envolvendo limites globais exigiria revisar o isolamento.

## ADR L3 — Reconciliação independente

Em uma leitura consistente, somar os lançamentos por conta e moeda e comparar com a projeção. Conferir também reservas ativas e transações sem contrapartida. Reportar divergências com seus IDs e interromper a demonstração em caso de erro. O reconciliador não corrige o diário automaticamente.
