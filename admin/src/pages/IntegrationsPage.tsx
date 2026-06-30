import { useEffect, useRef, useState } from "react"
import {
  Blocks,
  Plus,
  Trash2,
  RefreshCw,
  Loader2,
  Pencil,
  Upload,
  CheckCircle2,
  AlertTriangle,
} from "lucide-react"
import { toast } from "sonner"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Badge } from "@/components/ui/badge"
import { Switch } from "@/components/ui/switch"
import { Skeleton } from "@/components/ui/skeleton"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import {
  fetchIntegrations,
  createIntegration,
  updateIntegration,
  deleteIntegration,
  fetchIntegrationsHealth,
  type Integration,
  type IntegrationHealth,
} from "@/lib/api"

const MAX_LOGO_BYTES = 1.5 * 1024 * 1024 // 1.5 MB

function fileToDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(reader.result as string)
    reader.onerror = reject
    reader.readAsDataURL(file)
  })
}

function Logo({ name, logo }: { name: string; logo: string | null }) {
  const [broken, setBroken] = useState(false)
  const mono = name.slice(0, 2).toUpperCase() || "?"

  if (!logo || broken) {
    return (
      <div className="flex size-12 shrink-0 items-center justify-center rounded-xl bg-primary/10 text-sm font-semibold text-primary">
        {mono}
      </div>
    )
  }
  return (
    <img
      src={logo}
      alt={name}
      className="size-12 shrink-0 rounded-xl border bg-white object-contain p-1.5"
      onError={() => setBroken(true)}
    />
  )
}

function IntegrationFormDialog({
  open,
  onOpenChange,
  integration,
  onSaved,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  integration: Integration | null
  onSaved: () => void
}) {
  const isEdit = !!integration
  const [name, setName] = useState("")
  const [logo, setLogo] = useState<string | null>(null)
  const [code, setCode] = useState("")
  const [saving, setSaving] = useState(false)
  const fileRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    if (open) {
      setName(integration?.name ?? "")
      setLogo(integration?.logo_url ?? null)
      setCode(integration?.provider_code ?? "")
    }
  }, [open, integration])

  async function onFile(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0]
    if (!file) return
    if (!file.type.startsWith("image/")) {
      toast.error("Можно загрузить только изображение")
      return
    }
    if (file.size > MAX_LOGO_BYTES) {
      toast.error("Картинка больше 1.5 МБ")
      return
    }
    setLogo(await fileToDataUrl(file))
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!name.trim()) return
    setSaving(true)
    try {
      const codeVal = code.trim() || null
      if (isEdit) {
        await updateIntegration(integration!.id, {
          name: name.trim(),
          logo_url: logo,
          provider_code: codeVal,
        })
        toast.success("Изменения сохранены")
      } else {
        await createIntegration({ name: name.trim(), logo_url: logo, provider_code: codeVal })
        toast.success("Интеграция добавлена")
      }
      onOpenChange(false)
      onSaved()
    } catch {
      toast.error("Не удалось сохранить")
    } finally {
      setSaving(false)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <form onSubmit={submit}>
          <DialogHeader>
            <DialogTitle>{isEdit ? "Редактировать интеграцию" : "Новая интеграция"}</DialogTitle>
            <DialogDescription>
              {isEdit
                ? "Измените название или загрузите новый логотип."
                : "Укажите название и загрузите логотип. ID сгенерируется автоматически."}
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-4 py-4">
            <div className="grid gap-2">
              <Label htmlFor="name">Название</Label>
              <Input
                id="name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Например, Wildberries"
                required
              />
            </div>

            <div className="grid gap-2">
              <Label>Логотип</Label>
              <div className="flex items-center gap-3">
                <Logo name={name || "?"} logo={logo} />
                <input
                  ref={fileRef}
                  type="file"
                  accept="image/*"
                  className="hidden"
                  onChange={onFile}
                />
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => fileRef.current?.click()}
                >
                  <Upload className="mr-2 size-4" />
                  {logo ? "Заменить" : "Загрузить картинку"}
                </Button>
              </div>
              <p className="text-xs text-muted-foreground">PNG, JPG, SVG — до 1.5 МБ.</p>
            </div>

            <div className="grid gap-2">
              <Label htmlFor="code">Код сервиса</Label>
              <Input
                id="code"
                value={code}
                onChange={(e) => setCode(e.target.value)}
                placeholder="yandex (оставьте пустым, если адаптера ещё нет)"
              />
              <p className="text-xs text-muted-foreground">
                Связывает интеграцию с обработчиком на бэкенде. Сейчас доступен: <code>yandex</code>.
              </p>
            </div>
          </div>

          <DialogFooter>
            <Button type="submit" disabled={saving}>
              {saving && <Loader2 className="mr-2 size-4 animate-spin" />}
              {isEdit ? "Сохранить" : "Добавить"}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function HealthStatus({
  health,
  loading,
}: {
  health?: IntegrationHealth
  loading: boolean
}) {
  if (!health) {
    return loading ? (
      <span className="flex items-center gap-1 text-xs text-muted-foreground">
        <Loader2 className="size-3 animate-spin" /> проверка…
      </span>
    ) : null
  }
  switch (health.status) {
    case "ok":
      return (
        <span className="flex items-center gap-1 text-xs font-medium text-emerald-600">
          <CheckCircle2 className="size-3.5" /> Подключено
        </span>
      )
    case "token_expired":
      return (
        <span className="flex items-center gap-1 text-xs font-medium text-amber-600">
          <AlertTriangle className="size-3.5" /> Нужно обновить токен
        </span>
      )
    case "no_adapter":
      return <span className="text-xs text-muted-foreground">Витрина (нет адаптера)</span>
    case "error":
      return (
        <span
          className="flex items-center gap-1 text-xs font-medium text-red-600"
          title={health.detail ?? undefined}
        >
          <AlertTriangle className="size-3.5" /> Ошибка связи
        </span>
      )
    default:
      return null
  }
}

export function IntegrationsPage() {
  const [items, setItems] = useState<Integration[]>([])
  const [loading, setLoading] = useState(true)
  const [addOpen, setAddOpen] = useState(false)
  const [editing, setEditing] = useState<Integration | null>(null)
  const [health, setHealth] = useState<Record<string, IntegrationHealth>>({})
  const [healthLoading, setHealthLoading] = useState(false)

  async function loadHealth() {
    setHealthLoading(true)
    try {
      const arr = await fetchIntegrationsHealth()
      setHealth(Object.fromEntries(arr.map((h) => [h.integration_id, h])))
    } catch {
      // status indicator is best-effort; ignore failures
    } finally {
      setHealthLoading(false)
    }
  }

  async function load() {
    setLoading(true)
    try {
      setItems(await fetchIntegrations())
      loadHealth()
    } catch {
      toast.error("Не удалось загрузить интеграции")
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    load()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  async function toggle(it: Integration, enabled: boolean) {
    setItems((list) => list.map((x) => (x.id === it.id ? { ...x, enabled } : x)))
    try {
      await updateIntegration(it.id, { enabled })
      toast.success(enabled ? `${it.name} включён` : `${it.name} отключён`)
    } catch {
      setItems((list) => list.map((x) => (x.id === it.id ? { ...x, enabled: !enabled } : x)))
      toast.error("Не удалось изменить статус")
    }
  }

  async function remove(it: Integration) {
    if (!confirm(`Удалить интеграцию «${it.name}»?`)) return
    try {
      await deleteIntegration(it.id)
      setItems((list) => list.filter((x) => x.id !== it.id))
      toast.success("Интеграция удалена")
    } catch {
      toast.error("Не удалось удалить интеграцию")
    }
  }

  return (
    <Card className="border-none shadow-none">
      <CardHeader className="flex flex-row items-start justify-between gap-4 space-y-0">
        <div>
          <CardTitle className="flex items-center gap-2 text-xl">
            <Blocks className="size-5" />
            Интеграции
            <Badge variant="secondary" className="ml-1">
              {items.length}
            </Badge>
          </CardTitle>
          <CardDescription>
            Подключённые сервисы. Любой можно отредактировать или временно отключить.
          </CardDescription>
        </div>
        <div className="flex items-center gap-2">
          <Button variant="outline" size="icon" onClick={load} title="Обновить">
            <RefreshCw className="size-4" />
          </Button>
          <Button onClick={() => setAddOpen(true)}>
            <Plus className="mr-2 size-4" />
            Добавить
          </Button>
        </div>
      </CardHeader>
      <CardContent>
        {loading ? (
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {Array.from({ length: 3 }).map((_, i) => (
              <Skeleton key={i} className="h-28 w-full rounded-xl" />
            ))}
          </div>
        ) : items.length === 0 ? (
          <div className="flex h-40 items-center justify-center text-muted-foreground">
            Интеграций пока нет
          </div>
        ) : (
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {items.map((it) => (
              <Card key={it.id}>
                <CardContent className="flex items-center gap-4 p-4">
                  <Logo name={it.name} logo={it.logo_url} />
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-semibold">{it.name}</div>
                    <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1">
                      <Badge variant={it.enabled ? "default" : "secondary"}>
                        {it.enabled ? "Включён" : "Отключён"}
                      </Badge>
                      {it.enabled && (
                        <HealthStatus health={health[it.id]} loading={healthLoading} />
                      )}
                    </div>
                  </div>
                  <div className="flex flex-col items-center gap-1">
                    <Switch checked={it.enabled} onCheckedChange={(v) => toggle(it, v)} />
                    <div className="flex">
                      <Button
                        variant="ghost"
                        size="icon"
                        className="size-7 text-muted-foreground"
                        onClick={() => setEditing(it)}
                        title="Редактировать"
                      >
                        <Pencil className="size-4" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon"
                        className="size-7 text-muted-foreground hover:text-destructive"
                        onClick={() => remove(it)}
                        title="Удалить"
                      >
                        <Trash2 className="size-4" />
                      </Button>
                    </div>
                  </div>
                </CardContent>
              </Card>
            ))}
          </div>
        )}
      </CardContent>

      <IntegrationFormDialog
        open={addOpen}
        onOpenChange={setAddOpen}
        integration={null}
        onSaved={load}
      />
      <IntegrationFormDialog
        open={!!editing}
        onOpenChange={(o) => !o && setEditing(null)}
        integration={editing}
        onSaved={load}
      />
    </Card>
  )
}
