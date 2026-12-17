ALTER TABLE holds ADD CONSTRAINT scoped_hold UNIQUE (tenant,currency,id);
ALTER TABLE transactions ADD CONSTRAINT capture_scope FOREIGN KEY (tenant,currency,hold_id) REFERENCES holds(tenant,currency,id);
