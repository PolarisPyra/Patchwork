-- The capability version range and feature bitmask a paired device last advertised. Each is NULL
-- until the device reports capabilities (e.g. a browser pairing or pre-capability app leaves them
-- NULL).
ALTER TABLE devices ADD COLUMN cap_current INTEGER;
ALTER TABLE devices ADD COLUMN cap_min INTEGER;
ALTER TABLE devices ADD COLUMN cap_features INTEGER;
