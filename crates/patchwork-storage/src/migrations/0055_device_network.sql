-- The network display name (e.g. Tailscale, Ethernet, Custom) and normalized base URL a device
-- paired over, and the network a pending pairing code was created for.
ALTER TABLE devices ADD COLUMN network TEXT;
ALTER TABLE devices ADD COLUMN network_url TEXT;
ALTER TABLE pair_codes ADD COLUMN network TEXT;
ALTER TABLE pair_codes ADD COLUMN network_url TEXT;
