<script lang="ts" module>
  export const QUEUE_LABELS: Record<string, string> = {
    queue_enabled: "Route tickets by next reply",
    queue_team_category_id: "Waiting for Team",
    queue_user_category_id: "Waiting for User",
    queue_owner_category_id: "Waiting for Owner",
    queue_staff_role_ids: "Additional staff roles",
    queue_escalation_role_ids: "Owner escalation roles",
    queue_move_priority_tickets: "Move priority tickets too",
    queue_internal_prefixes: "Ignore messages starting with",
  };
</script>

<script lang="ts">
  import { untrack } from "svelte";

  import FieldEditor from "./FieldEditor.svelte";
  import { Input, Label, Textarea } from "@/components/ui";
  import {
    channelTypeLabel,
    isChannelIdKey,
    isRoleIdKey,
    type ChannelOpt,
    type RoleOpt,
  } from "@/hooks/useGuildPickers.svelte";
  import { FIELD_LABELS, prettifyKey } from "@/lib/sections";

  type Props = {
    fieldKey: string;
    value: unknown;
    disabled: boolean;
    channels: ChannelOpt[];
    roles: RoleOpt[];
    onChange: (v: unknown) => void;
  };

  let { fieldKey, value, disabled, channels, roles, onChange }: Props = $props();

  const rowClass =
    "grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-center";
  const rowClassTop =
    "grid grid-cols-1 gap-2 py-2.5 sm:grid-cols-[minmax(140px,240px)_1fr] sm:items-start";

  const isQueue = $derived(
    fieldKey === "queue" &&
      !!value &&
      typeof value === "object" &&
      "team_category_id" in (value as object),
  );
  const queue = $derived(isQueue ? (value as Record<string, unknown>) : {});
  const categoryChannels = $derived(channels.filter((c) => c.type === 4));

  const label = $derived(
    QUEUE_LABELS[fieldKey] || FIELD_LABELS[fieldKey] || prettifyKey(fieldKey),
  );

  const isStringList = $derived(
    Array.isArray(value) && value.every((x) => typeof x === "string"),
  );
  const list = $derived(isStringList ? (value as string[]) : []);
  const isRoleList = $derived(
    /role_ids$/.test(fieldKey) || fieldKey === "allowed_role_ids",
  );
  const selected = $derived(new Set(list));

  const isCh = $derived(isChannelIdKey(fieldKey));
  const isRo = $derived(isRoleIdKey(fieldKey));
  const usePicker = $derived(
    typeof value === "string" &&
      ((isCh && channels.length > 0) || (isRo && roles.length > 0)),
  );
  const knownOption = $derived(
    typeof value === "string" &&
      (isCh ? channels : roles).some((o) => o.id === value),
  );

  // Prefix lists are edited uncontrolled so leading/trailing whitespace and
  // blank lines can be typed; the initial text is fixed for this instance.
  const initialPrefixes = untrack(() =>
    fieldKey === "queue_internal_prefixes" && Array.isArray(value)
      ? (value as string[]).join("\n")
      : "",
  );

  function parseLines(text: string): string[] {
    return text
      .split("\n")
      .map((s) => s.trim())
      .filter(Boolean);
  }

  function toggleRole(id: string, checked: boolean) {
    const next = new Set(selected);
    if (checked) next.add(id);
    else next.delete(id);
    onChange(Array.from(next));
  }
</script>

{#if isQueue}
  <fieldset {disabled} class="min-w-0 space-y-2 py-4">
    <legend class="font-semibold">Ticket queues</legend>
    <p class="text-sm text-muted-foreground">
      Choose a Discord category for each status. New tickets and customer
      replies go to Team. Staff replies go to User. Authorized staff can use
      <code>!ticket status owner</code> to request a decision. A blank category
      only tracks the status.
    </p>
    {#each Object.keys(QUEUE_LABELS) as id (id)}
      {const key = $derived(id.slice("queue_".length))}
      {#if key in queue}
        <FieldEditor
          fieldKey={id}
          value={queue[key]}
          {disabled}
          channels={categoryChannels}
          {roles}
          onChange={(v) => onChange({ ...queue, [key]: v })}
        />
      {/if}
    {/each}
  </fieldset>
{:else if typeof value === "boolean"}
  <div class={rowClass}>
    <Label for={fieldKey}>{label}</Label>
    <input
      id={fieldKey}
      type="checkbox"
      class="h-[18px] w-[18px] accent-[hsl(var(--primary))]"
      checked={value}
      {disabled}
      onchange={(e) => onChange(e.currentTarget.checked)}
    />
  </div>
{:else if typeof value === "number"}
  <div class={rowClass}>
    <Label for={fieldKey}>{label}</Label>
    <Input
      id={fieldKey}
      type="number"
      value={String(value)}
      {disabled}
      oninput={(e: Event & { currentTarget: HTMLInputElement }) =>
        onChange(Number(e.currentTarget.value))}
    />
  </div>
{:else if typeof value === "string"}
  {#if usePicker}
    <div class={rowClass}>
      <Label for={fieldKey}>{label}</Label>
      <select
        id={fieldKey}
        {disabled}
        class="h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
        onchange={(e) => onChange(e.currentTarget.value)}
      >
        <option value="" selected={value === ""}>— none —</option>
        {#if !knownOption && value}
          <option {value} selected>unknown id · {value}</option>
        {/if}
        {#if isCh}
          {#each channels as c (c.id)}
            <option value={c.id} selected={c.id === value}>
              {channelTypeLabel(c.type)} {c.name}
            </option>
          {/each}
        {:else}
          {#each roles as r (r.id)}
            <option value={r.id} selected={r.id === value}>{r.name}</option>
          {/each}
        {/if}
      </select>
    </div>
  {:else}
    <div class={rowClass}>
      <Label for={fieldKey}>{label}</Label>
      <Input
        id={fieldKey}
        type="text"
        {value}
        {disabled}
        oninput={(e: Event & { currentTarget: HTMLInputElement }) =>
          onChange(e.currentTarget.value)}
      />
    </div>
  {/if}
{:else if isStringList}
  {#if isRoleList && roles.length > 0}
    <div class={rowClassTop}>
      <Label>{label}</Label>
      <div
        class="max-h-48 space-y-1.5 overflow-y-auto rounded-md border border-border p-2"
        role="group"
        aria-label={label}
      >
        {#each roles as r (r.id)}
          <label class="flex items-center gap-2 text-sm text-foreground">
            <input
              type="checkbox"
              class="h-4 w-4 accent-[hsl(var(--primary))]"
              checked={selected.has(r.id)}
              {disabled}
              onchange={(e) => toggleRole(r.id, e.currentTarget.checked)}
            />
            <span>{r.name}</span>
            <span class="text-[11px] text-muted-foreground">{r.id}</span>
          </label>
        {/each}
        <p class="pt-1 text-[11px] text-muted-foreground">
          {fieldKey === "queue_escalation_role_ids"
            ? "If empty, only the server owner can escalate or release an owner decision."
            : fieldKey === "queue_staff_role_ids"
              ? "The ticket support role and server owner are included automatically."
              : "Empty ticket allow-lists let anyone open a ticket."}
        </p>
      </div>
    </div>
  {:else}
    <div class={rowClassTop}>
      <Label for={fieldKey}>{label}</Label>
      <Textarea
        id={fieldKey}
        value={fieldKey === "queue_internal_prefixes"
          ? initialPrefixes
          : list.join("\n")}
        {disabled}
        placeholder="one per line"
        oninput={(e: Event & { currentTarget: HTMLTextAreaElement }) =>
          onChange(parseLines(e.currentTarget.value))}
      />
    </div>
  {/if}
{:else}
  <div class={rowClassTop}>
    <Label for={fieldKey}>{label}</Label>
    <Textarea
      id={fieldKey}
      value={JSON.stringify(value, null, 2)}
      {disabled}
      oninput={(e: Event & { currentTarget: HTMLTextAreaElement }) => {
        try {
          onChange(JSON.parse(e.currentTarget.value));
        } catch {
          /* keep typing */
        }
      }}
    />
  </div>
{/if}
