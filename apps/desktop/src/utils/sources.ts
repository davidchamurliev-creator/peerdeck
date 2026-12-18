export interface SmartSourceHandlers {
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
}

export async function connectSmartSource(
  rawInput: string,
  handlers: SmartSourceHandlers
): Promise<void> {
  const value = rawInput.trim();
  if (!value) {
    throw new Error("Paste a source link or share code.");
  }

  if (/^https?:\/\//i.test(value)) {
    await handlers.onAddHttps(value);
    return;
  }

  if (
    /^(peerdeck:\/\/swarm\/|iroh:|opendepot:\/\/)/i.test(value) ||
    /^[0-9a-f]{64}$/i.test(value)
  ) {
    await handlers.onAddIroh(value);
    return;
  }

  if (/^ed25519:/i.test(value)) {
    const parts = value.split(/\s+/);
    await handlers.onAddDht(parts[0], parts[1]);
    return;
  }

  if (/^[a-z0-9.-]+\.[a-z]{2,}(\/|$)/i.test(value) && !value.includes(" ")) {
    await handlers.onAddHttps(`https://${value}`);
    return;
  }

  await handlers.onAddIroh(value);
}
