-- What a paired device says about itself, which the lists of devices show under its name. Each
-- is NULL until the device says, as one paired by an older app or a browser never does.
ALTER TABLE devices ADD COLUMN model TEXT;
ALTER TABLE devices ADD COLUMN os TEXT;
ALTER TABLE devices ADD COLUMN app_version TEXT;
