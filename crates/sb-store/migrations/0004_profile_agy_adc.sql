-- Antigravity CLI accounts per profile through Google Application Default Credentials (11 §4.5).
-- Only the path of the credentials file is stored; the file is never opened by Switchbay.
ALTER TABLE profiles ADD COLUMN agy_adc_file TEXT;
