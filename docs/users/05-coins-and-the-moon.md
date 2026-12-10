# Coins, fees and the moon

*What the two coins are for, what things cost, and how time works.*

## Sabbat (SBBT)

The main coin. It pays every fee, it is what you hold and send, and on the
mainnet there will be exactly **100,000,000**, all made at genesis and never
more:

| Share | For |
|---|---|
| 45% | the community |
| 25% | the treasury |
| 15% | the founders |
| 15% | the ecosystem |

Sabbat has 6 decimal places, so the smallest amount is 0.000001 SBBT.

## Esbat (ESBT)

The validators' coin. A validator locks a **bond** of Esbat to take a seat in
the circle, and earns Esbat for its work every slot. It is a whole number (no
decimals). When a seat is given up, its bond stays locked for about three
days, then comes back.

## Fees

Every transaction pays a fee in Sabbat:

- a base of **0.001 SBBT**,
- plus **0.00001 SBBT per unit of gas** a spell call uses (storing data uses
  more gas the more bytes it writes),
- plus **0.00001 SBBT per byte** when deploying a spell.

All fees go to the validators who did the work, shared by how useful each was.
Your wallet always shows the most a transaction can cost before you sign.

## The moon

| | |
|---|---|
| A slot | 4 seconds; at most one block |
| A phase | 333 slots, about 22 minutes |
| A moon | 8 phases, 2,664 slots, about 3 hours |

New validators join, and leaving ones go, only at a **new moon**, so the
circle never changes by surprise. The **Moon** page shows where we are.

## The circle

A block is final once two thirds of the circle vote for it. Each validator
signs its vote with a one-time key that burns as it is used, so even a stolen
machine cannot vote twice. Validators earn points for votes (10), proposals
(20) and transactions carried (2 each), and the slot's reward is shared by
points.
