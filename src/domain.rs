use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

pub const MAX_MINOR: i64 = (1_i64 << 53) - 1;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema, PartialEq, Eq, sqlx::Type)]
#[sqlx(transparent)]
#[serde(transparent)]
pub struct AccountId(pub Uuid);
#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema, PartialEq, Eq, sqlx::Type)]
#[sqlx(transparent)]
#[serde(transparent)]
pub struct TransferId(pub Uuid);

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text")]
pub enum Currency {
    BRL,
    USD,
    EUR,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema, sqlx::Type)]
#[sqlx(transparent)]
#[serde(transparent)]
pub struct Money(pub i64);

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub name: String,
    pub currency: Currency,
    #[serde(default)]
    pub opening_minor: i64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema, sqlx::FromRow)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    pub from_id: AccountId,
    pub to_id: AccountId,
    pub currency: Currency,
    pub amount_minor: Money,
}

#[derive(Serialize)]
pub enum Action {
    Open(Open),
    Transfer(Movement),
    Hold(Movement),
    Capture(Uuid),
    Release(Uuid),
    Reverse(TransferId),
}

impl Action {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Open(_) => "open",
            Self::Transfer(_) => "transfer",
            Self::Hold(_) => "hold",
            Self::Capture(_) => "capture",
            Self::Release(_) => "release",
            Self::Reverse(_) => "reverse",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq, thiserror::Error)]
#[serde(rename_all = "snake_case")]
#[error("{self:?}")]
pub enum Rejection {
    InvalidAmount,
    InvalidName,
    SameAccount,
    Missing,
    CurrencyMismatch,
    InsufficientFunds,
    Overflow,
    AlreadyFinal,
    AlreadyReversed,
    KeyConflict,
    InvalidReversal,
}
pub type Decision = Result<Uuid, Rejection>;

pub fn validate(
    m: Movement,
    available: i64,
    destination: i64,
    transferring: bool,
) -> Result<(), Rejection> {
    if m.from_id == m.to_id {
        return Err(Rejection::SameAccount);
    }
    if !(1..=MAX_MINOR).contains(&m.amount_minor.0) {
        return Err(Rejection::InvalidAmount);
    }
    if available < m.amount_minor.0 {
        return Err(Rejection::InsufficientFunds);
    }
    if transferring
        && destination
            .checked_add(m.amount_minor.0)
            .is_none_or(|v| v > MAX_MINOR)
    {
        return Err(Rejection::Overflow);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(amount: i64) -> Movement {
        Movement {
            from_id: AccountId(Uuid::nil()),
            to_id: AccountId(Uuid::from_u128(1)),
            currency: Currency::BRL,
            amount_minor: Money(amount),
        }
    }

    #[test]
    fn fail_closed() {
        assert_eq!(
            validate(sample(-1), 10, 0, true),
            Err(Rejection::InvalidAmount)
        );
        assert_eq!(
            validate(sample(0), 10, 0, true),
            Err(Rejection::InvalidAmount)
        );
        assert_eq!(
            validate(sample(1), 10, i64::MAX, true),
            Err(Rejection::Overflow)
        );
        assert_eq!(
            validate(sample(1), 10, MAX_MINOR, true),
            Err(Rejection::Overflow)
        );
        assert_eq!(validate(sample(10), 10, 0, true), Ok(()));
        let mut m = sample(1);
        m.to_id = m.from_id;
        assert_eq!(validate(m, 10, 0, true), Err(Rejection::SameAccount));
    }

    proptest::proptest! {
        #[test]
        fn accepted_transfer_conserves_total(a in 0..MAX_MINOR,b in 0..MAX_MINOR,n in 1..MAX_MINOR) {
            if validate(sample(n),a,b,true).is_ok(){
                assert!(a-n>=0 && b+n<=MAX_MINOR);
                assert_eq!(a+b,(a-n)+(b+n));
            }else{assert!(a<n || b+n>MAX_MINOR)}
        }
    }
}
