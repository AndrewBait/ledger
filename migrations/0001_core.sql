CREATE TABLE accounts (
    id uuid PRIMARY KEY,
    tenant text NOT NULL,
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 80),
    currency text NOT NULL CHECK (currency IN ('BRL','USD','EUR')),
    system_account boolean NOT NULL DEFAULT false,
    posted bigint NOT NULL DEFAULT 0,
    reserved bigint NOT NULL DEFAULT 0 CHECK(reserved >= 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (tenant,currency,id),
    CHECK (system_account OR (posted >= reserved AND posted <= 9007199254740991))
);

CREATE TABLE holds (
    id uuid PRIMARY KEY,
    tenant text NOT NULL,
    from_id uuid NOT NULL,
    to_id uuid NOT NULL,
    amount_minor bigint NOT NULL CHECK(amount_minor > 0),
    currency text NOT NULL,
    status text NOT NULL DEFAULT 'active' CHECK(status IN ('active','captured','released')),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY(tenant,currency,from_id) REFERENCES accounts(tenant,currency,id),
    FOREIGN KEY(tenant,currency,to_id) REFERENCES accounts(tenant,currency,id),
    CHECK(from_id <> to_id)
);
CREATE INDEX active_holds ON holds(from_id) WHERE status='active';

CREATE TABLE transactions (
    id uuid PRIMARY KEY,
    tenant text NOT NULL,
    from_id uuid NOT NULL,
    to_id uuid NOT NULL,
    amount_minor bigint NOT NULL CHECK(amount_minor > 0),
    currency text NOT NULL,
    kind text NOT NULL CHECK(kind IN ('transfer','opening','capture','reversal')),
    reversal_of uuid UNIQUE,
    hold_id uuid UNIQUE REFERENCES holds(id),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (tenant,currency,id),
    FOREIGN KEY(tenant,currency,from_id) REFERENCES accounts(tenant,currency,id),
    FOREIGN KEY(tenant,currency,to_id) REFERENCES accounts(tenant,currency,id),
    FOREIGN KEY(tenant,currency,reversal_of) REFERENCES transactions(tenant,currency,id),
    CHECK(from_id <> to_id),
    CHECK((kind='capture')=(hold_id IS NOT NULL)),
    CHECK((kind='reversal')=(reversal_of IS NOT NULL))
);
CREATE INDEX transactions_recent ON transactions(tenant,created_at DESC);

CREATE TABLE entries (
    seq bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    transfer_id uuid NOT NULL,
    tenant text NOT NULL,
    currency text NOT NULL,
    account_id uuid NOT NULL,
    amount_minor bigint NOT NULL CHECK(amount_minor <> 0),
    FOREIGN KEY(tenant,currency,account_id) REFERENCES accounts(tenant,currency,id),
    FOREIGN KEY(tenant,currency,transfer_id) REFERENCES transactions(tenant,currency,id),
    UNIQUE(transfer_id,account_id)
);
CREATE INDEX statement ON entries(account_id,seq DESC);

-- At most one debit and one credit per transaction. Validate direction and
-- amount before insert, then verify completeness just before commit.
CREATE FUNCTION entry_matches() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT FROM transactions t WHERE t.id=NEW.transfer_id AND
         ((t.from_id=NEW.account_id AND NEW.amount_minor=-t.amount_minor)
         OR (t.to_id=NEW.account_id AND NEW.amount_minor=t.amount_minor))) THEN
        RAISE EXCEPTION 'entry does not match transaction';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER match BEFORE INSERT ON entries FOR EACH ROW EXECUTE FUNCTION entry_matches();

CREATE FUNCTION check_pair() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (SELECT COUNT(*) <> 2 OR SUM(amount_minor) <> 0 FROM entries WHERE transfer_id=NEW.id) THEN
        RAISE EXCEPTION 'unbalanced journal';
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER balanced AFTER INSERT ON transactions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION check_pair();

CREATE FUNCTION deny_edit() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'immutable journal'; END $$;
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON entries FOR EACH STATEMENT EXECUTE FUNCTION deny_edit();
CREATE TRIGGER immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON transactions FOR EACH STATEMENT EXECUTE FUNCTION deny_edit();

CREATE TABLE decisions (
    tenant text NOT NULL, operation text NOT NULL, key text NOT NULL,
    digest bytea NOT NULL, result jsonb,
    PRIMARY KEY(tenant,operation,key)
);

CREATE TABLE outbox (
    id uuid PRIMARY KEY,
    transfer_id uuid UNIQUE NOT NULL REFERENCES transactions(id),
    event jsonb NOT NULL,
    attempts integer NOT NULL DEFAULT 0,
    next_try timestamptz NOT NULL DEFAULT now(),
    delivered_at timestamptz
);
CREATE INDEX pending ON outbox(next_try) WHERE delivered_at IS NULL;
