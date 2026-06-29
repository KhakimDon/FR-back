import { useEffect, useState } from "react"
import {
  Eye,
  EyeOff,
  Copy,
  Trash2,
  RefreshCw,
  Search,
  Users as UsersIcon,
} from "lucide-react"
import { toast } from "sonner"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Badge } from "@/components/ui/badge"
import { Skeleton } from "@/components/ui/skeleton"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table"
import { fetchUsers, deleteUser, type AdminUser } from "@/lib/api"

function initials(u: AdminUser): string {
  const base = u.name?.trim() || u.phone || "?"
  return base.slice(0, 2).toUpperCase()
}

function PasswordCell({ value }: { value: string | null }) {
  const [shown, setShown] = useState(false)

  if (!value) {
    return <span className="text-muted-foreground">—</span>
  }

  async function copy() {
    await navigator.clipboard.writeText(value!)
    toast.success("Пароль скопирован")
  }

  return (
    <div className="flex items-center gap-1.5">
      <code className="rounded bg-muted px-2 py-1 font-mono text-sm">
        {shown ? value : "•".repeat(Math.min(value.length, 10))}
      </code>
      <Button
        variant="ghost"
        size="icon"
        className="size-7 text-muted-foreground"
        onClick={() => setShown((s) => !s)}
      >
        {shown ? <EyeOff className="size-4" /> : <Eye className="size-4" />}
      </Button>
      <Button
        variant="ghost"
        size="icon"
        className="size-7 text-muted-foreground"
        onClick={copy}
      >
        <Copy className="size-4" />
      </Button>
    </div>
  )
}

export function UsersPage() {
  const [users, setUsers] = useState<AdminUser[]>([])
  const [loading, setLoading] = useState(true)
  const [query, setQuery] = useState("")

  async function load() {
    setLoading(true)
    try {
      setUsers(await fetchUsers())
    } catch {
      toast.error("Не удалось загрузить пользователей")
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    load()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  async function onDelete(u: AdminUser) {
    if (!confirm(`Удалить пользователя ${u.name || u.phone || u.id}?`)) return
    try {
      await deleteUser(u.id)
      setUsers((list) => list.filter((x) => x.id !== u.id))
      toast.success("Пользователь удалён")
    } catch {
      toast.error("Не удалось удалить пользователя")
    }
  }

  const filtered = users.filter((u) => {
    const q = query.toLowerCase()
    return (
      (u.name?.toLowerCase().includes(q) ?? false) ||
      (u.phone?.toLowerCase().includes(q) ?? false)
    )
  })

  return (
    <Card className="border-none shadow-none">
      <CardHeader className="flex flex-row items-start justify-between gap-4 space-y-0">
        <div>
          <CardTitle className="flex items-center gap-2 text-xl">
            <UsersIcon className="size-5" />
            Пользователи
            <Badge variant="secondary" className="ml-1">
              {users.length}
            </Badge>
          </CardTitle>
          <CardDescription>
            Все зарегистрированные аккаунты: телефон и пароль.
          </CardDescription>
        </div>
        <div className="flex items-center gap-2">
          <div className="relative">
            <Search className="absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
            <Input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Поиск…"
              className="w-56 pl-8"
            />
          </div>
          <Button variant="outline" size="icon" onClick={load} title="Обновить">
            <RefreshCw className="size-4" />
          </Button>
        </div>
      </CardHeader>
      <CardContent>
        <div className="overflow-hidden rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow className="bg-muted/50">
                <TableHead>Пользователь</TableHead>
                <TableHead>Телефон</TableHead>
                <TableHead>Пароль</TableHead>
                <TableHead className="text-center">Заказы</TableHead>
                <TableHead className="w-12"></TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {loading ? (
                Array.from({ length: 4 }).map((_, i) => (
                  <TableRow key={i}>
                    <TableCell colSpan={5}>
                      <Skeleton className="h-9 w-full" />
                    </TableCell>
                  </TableRow>
                ))
              ) : filtered.length === 0 ? (
                <TableRow>
                  <TableCell colSpan={5} className="h-24 text-center text-muted-foreground">
                    Пользователи не найдены
                  </TableCell>
                </TableRow>
              ) : (
                filtered.map((u) => (
                  <TableRow key={u.id}>
                    <TableCell>
                      <div className="flex items-center gap-3">
                        <div className="flex size-9 items-center justify-center rounded-full bg-primary/10 text-sm font-medium text-primary">
                          {initials(u)}
                        </div>
                        <div className="flex flex-col">
                          <span className="font-medium">{u.name || "—"}</span>
                          <span className="text-sm text-muted-foreground">
                            {u.phone || "—"}
                          </span>
                        </div>
                      </div>
                    </TableCell>
                    <TableCell>
                      {u.phone ? (
                        <span className="font-mono text-sm">{u.phone}</span>
                      ) : (
                        <span className="text-muted-foreground">—</span>
                      )}
                    </TableCell>
                    <TableCell>
                      <PasswordCell value={u.password} />
                    </TableCell>
                    <TableCell>
                      <div className="flex items-center justify-center gap-1.5">
                        <span
                          className="rounded-md bg-muted px-2 py-0.5 text-sm font-medium"
                          title="Всего заказывал"
                        >
                          {u.orders_total}
                        </span>
                        <span
                          className="rounded-md bg-emerald-500/10 px-2 py-0.5 text-sm font-medium text-emerald-600"
                          title="Поехал (успешно)"
                        >
                          ✓ {u.orders_committed}
                        </span>
                        <span
                          className="rounded-md bg-red-500/10 px-2 py-0.5 text-sm font-medium text-red-600"
                          title="Отменил"
                        >
                          ✕ {u.orders_cancelled}
                        </span>
                      </div>
                    </TableCell>
                    <TableCell>
                      <Button
                        variant="ghost"
                        size="icon"
                        className="size-8 text-muted-foreground hover:text-destructive"
                        onClick={() => onDelete(u)}
                        title="Удалить"
                      >
                        <Trash2 className="size-4" />
                      </Button>
                    </TableCell>
                  </TableRow>
                ))
              )}
            </TableBody>
          </Table>
        </div>
      </CardContent>
    </Card>
  )
}
