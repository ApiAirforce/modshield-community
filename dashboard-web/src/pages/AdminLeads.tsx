import { useCallback, useEffect, useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { api, jsonMethod } from "@/lib/api";
import { useToast } from "@/lib/toast";

type Lead = {
  id: string;
  company?: string;
  contact_name?: string;
  email?: string;
  status?: string;
  use_case?: string;
  expected_volume?: string;
  created_unix?: number;
  unread_inbound?: boolean;
  phone?: string;
};

export function AdminLeads() {
  const { toast } = useToast();
  const [status, setStatus] = useState("");
  const [q, setQ] = useState("");
  const [leads, setLeads] = useState<Lead[]>([]);
  const [counts, setCounts] = useState<Record<string, number>>({});
  const [openId, setOpenId] = useState<string | null>(null);
  const [detail, setDetail] = useState<Record<string, unknown> | null>(null);

  const load = useCallback(async () => {
    const qs = new URLSearchParams();
    if (status) qs.set("status", status);
    if (q) qs.set("q", q);
    qs.set("limit", "200");
    const r = await api<{
      leads?: Lead[];
      counts?: Record<string, number>;
    }>(`/api/admin/leads?${qs}`);
    if (r.ok) {
      setLeads(r.body.leads || []);
      setCounts(r.body.counts || {});
    }
  }, [status, q]);

  useEffect(() => {
    if (openId) return;
    void load();
  }, [load, openId]);

  useEffect(() => {
    if (!openId) {
      setDetail(null);
      return;
    }
    void (async () => {
      const r = await api<Record<string, unknown>>(
        `/api/admin/leads/${encodeURIComponent(openId)}`,
      );
      if (r.ok) setDetail(r.body);
      else {
        toast(r.body.error || "failed", "err");
        setOpenId(null);
      }
    })();
  }, [openId, toast]);

  if (openId && detail) {
    const lead = (detail.lead || {}) as Lead & Record<string, unknown>;
    const messages = (detail.messages || []) as {
      direction?: string;
      channel?: string;
      body?: string;
      subject?: string;
      created_unix?: number;
    }[];
    return (
      <div className="space-y-3">
        <Button type="button" variant="outline" size="sm" onClick={() => setOpenId(null)}>
          ← Back to list
        </Button>
        <Card>
          <CardHeader>
            <CardTitle>{lead.company || lead.id}</CardTitle>
            <CardDescription>
              {lead.contact_name} · {lead.email} ·{" "}
              <Badge variant="default">{lead.status || "?"}</Badge>
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-2 text-sm">
            <p>
              <span className="text-muted-foreground">Use case:</span>{" "}
              {String(lead.use_case || "—")}
            </p>
            <p>
              <span className="text-muted-foreground">Volume:</span>{" "}
              {String(lead.expected_volume || "—")}
            </p>
            <div className="flex flex-wrap gap-2 pt-2">
              {["new", "contacted", "qualified", "closed", "spam", "archived"].map(
                (st) => (
                  <Button
                    key={st}
                    type="button"
                    size="sm"
                    variant={lead.status === st ? "default" : "outline"}
                    onClick={async () => {
                      const r = await api(
                        `/api/admin/leads/${encodeURIComponent(openId)}`,
                        jsonMethod("PATCH", { status: st }),
                      );
                      if (r.ok) {
                        toast(`Status → ${st}`, "ok");
                        setDetail({
                          ...detail,
                          lead: { ...lead, status: st },
                        });
                      } else toast(r.body.error || "failed", "err");
                    }}
                  >
                    {st}
                  </Button>
                ),
              )}
            </div>
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle className="text-base">Thread</CardTitle>
          </CardHeader>
          <CardContent className="space-y-3">
            {messages.length === 0 ? (
              <p className="text-sm text-muted-foreground">No messages yet.</p>
            ) : (
              messages.map((m, i) => (
                <div
                  key={i}
                  className="rounded-md border border-border px-3 py-2 text-sm"
                >
                  <div className="text-xs text-muted-foreground">
                    {m.direction === "outbound" ? "→" : "←"} {m.channel} ·{" "}
                    {m.created_unix
                      ? new Date(m.created_unix * 1000).toLocaleString()
                      : ""}
                    {m.subject ? ` · ${m.subject}` : ""}
                  </div>
                  <pre className="mt-1 whitespace-pre-wrap font-sans text-sm">
                    {m.body || ""}
                  </pre>
                </div>
              ))
            )}
            <form
              className="space-y-2 border-t border-border pt-3"
              onSubmit={async (e) => {
                e.preventDefault();
                const fd = new FormData(e.currentTarget);
                const body = String(fd.get("body") || "").trim();
                const channel = String(fd.get("channel") || "note");
                if (!body) return;
                const r = await api(
                  `/api/admin/leads/${encodeURIComponent(openId)}/messages`,
                  jsonMethod("POST", { body, channel }),
                );
                if (r.ok) {
                  toast("Sent", "ok");
                  e.currentTarget.reset();
                  const d = await api(
                    `/api/admin/leads/${encodeURIComponent(openId)}`,
                  );
                  if (d.ok) setDetail(d.body);
                } else toast(r.body.error || "failed", "err");
              }}
            >
              <select
                name="channel"
                className="h-9 rounded-md border border-input bg-background px-2 text-sm"
                defaultValue="note"
              >
                <option value="note">Internal note</option>
                <option value="email">Email</option>
                <option value="sms">SMS</option>
              </select>
              <textarea
                name="body"
                required
                rows={3}
                placeholder="Message or note…"
                className="w-full rounded-md border border-input bg-background px-3 py-2 text-sm"
              />
              <Button type="submit" size="sm">
                Post
              </Button>
            </form>
          </CardContent>
        </Card>
      </div>
    );
  }

  const chips = ["", "new", "contacted", "qualified", "closed", "spam", "archived"];

  return (
    <Card>
      <CardHeader>
        <CardTitle>Enterprise leads</CardTitle>
        <CardDescription>
          Contact-form inquiries. Full keyboard UI remains on classic /legacy if
          needed.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <div className="flex flex-wrap gap-1.5">
          {chips.map((st) => {
            const label = st || "all";
            const count = st
              ? counts[st] || 0
              : ["new", "contacted", "qualified", "closed", "spam"].reduce(
                  (a, k) => a + (counts[k] || 0),
                  0,
                );
            return (
              <Button
                key={label}
                type="button"
                size="sm"
                variant={status === st ? "default" : "outline"}
                onClick={() => setStatus(st)}
              >
                {label} ({count})
              </Button>
            );
          })}
        </div>
        <div className="flex gap-2">
          <Input
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search company, email…"
            className="max-w-sm"
          />
          <Button type="button" size="sm" onClick={() => void load()}>
            Search
          </Button>
        </div>
        <div className="overflow-x-auto">
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b border-border text-left text-muted-foreground">
                <th className="py-2">Company</th>
                <th className="py-2">Status</th>
                <th className="py-2">Use case</th>
                <th className="py-2">Created</th>
              </tr>
            </thead>
            <tbody>
              {leads.length === 0 ? (
                <tr>
                  <td colSpan={4} className="py-4 text-muted-foreground">
                    No leads.
                  </td>
                </tr>
              ) : (
                leads.map((l) => (
                  <tr
                    key={l.id}
                    className="cursor-pointer border-b border-border/50 hover:bg-secondary/40"
                    onClick={() => setOpenId(l.id)}
                  >
                    <td className="py-2">
                      <strong>{l.company}</strong>
                      {l.unread_inbound ? (
                        <Badge className="ml-1" variant="warn">
                          unread
                        </Badge>
                      ) : null}
                      <div className="text-xs text-muted-foreground">
                        {l.contact_name} · {l.email}
                      </div>
                    </td>
                    <td className="py-2">{l.status}</td>
                    <td className="py-2">{l.use_case}</td>
                    <td className="py-2">
                      {l.created_unix
                        ? new Date(l.created_unix * 1000).toLocaleString()
                        : "—"}
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>
      </CardContent>
    </Card>
  );
}
