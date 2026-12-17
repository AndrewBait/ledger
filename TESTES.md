# Ledger — ensaio das 10 mil transferências

[Decisões](ARQUITETURA.md)

## Protocolo de concorrência

1. Criar banco descartável. Financiar A com 100.000 centavos por lançamento de abertura. B inicia em zero. Isolar as duas carteiras de outras escritas, sem reservas e sem limites de negócio adicionais.
2. Preparar 10.000 operações de A para B com 100 centavos cada e chaves distintas. Registrar o estado inicial e identificar a rodada. Sincronizar a partida no gerador externo com uma barreira.
3. Medir concorrência efetiva, requisições iniciadas, filas no cliente, pool e espera por lock. Se o equipamento exigir lotes, publicar a concorrência real. Dez mil operações totais não demonstram, por si, dez mil conexões simultâneas.
4. Repetir respostas perdidas com a mesma chave. Contar decisões únicas. Se houver resultado desconhecido, timeout sem resolução, 429 ou erro de infraestrutura pendente, classificar a rodada como inconclusiva.
5. Consultar o diário independentemente da resposta HTTP. Excluir a abertura da contagem de transferências. Reconstituir cada saldo em ordem de lançamento da conta e conferir os invariantes em cada passo.

| Evidência | Valor esperado em rodada válida |
|---|---|
| Decisões terminais | 1.000 aprovadas e 9.000 por saldo insuficiente |
| Lançamentos das transferências | 2.000, com soma zero por par |
| Saldo A / B | 0 / 100.000 centavos |
| Saldo total e menor disponível | Total constante de 100.000 centavos e mínimo de zero |
| Outbox, quando habilitada | 1.000 eventos únicos de sucesso |

## Testes complementares

| Caso | Falha investigada | Critério |
|---|---|---|
| Proptest com sequências de reserva, captura, liberação e estorno | Combinações imprevistas | Modelo simples em memória e banco concordam a cada etapa. |
| Repetir a mesma chave em paralelo | Duplo débito | Uma única decisão, um único par de entradas em caso de sucesso. |
| Encerrar transação após a primeira entrada | Commit parcial | Nenhuma entrada, projeção ou evento residual. |
| Transferências A→B e B→A | Contenção e ordem de locks | Ambas terminam com resultado conhecido e reconciliação válida. |
| Captura e liberação concorrentes | Uso duplo da reserva | Uma única transição final. |
| Estornar duas vezes | Criação indevida de saldo | Um único lançamento compensatório por transferência. |
| Valores extremos, moeda divergente, conta alheia | Overflow e acesso indevido | Rejeição sem alteração patrimonial. |
| Divergência injetada em projeção de laboratório | Validar o próprio reconciliador | Detectar a conta e a diferença exata. |

Apresentar histograma de espera por lock e comparação entre uma conta disputada e pares independentes. Guardar sementes do Proptest, resultados brutos e relatório de reconciliação.
