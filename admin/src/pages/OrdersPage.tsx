import { useEffect, useState } from "react"
import { History, RefreshCw, Search, MapPin, ArrowRight } from "lucide-react"
import { toast } from "sonner"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Badge } from "@/components/ui/badge"
import { Skeleton } from "@/components/ui/skeleton"
import {
  Card,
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
import { fetchOrders, type AdminOrder } from "@/lib/api"

const STATUS: Record<
  string,
  { label: string; variant: "default" | "secondary" | "destructive" | "outline" }
> = {
  committed: { label: "Поехал", variant: "default" },
  cancelled: { label: "Отменён", variant: "destructive" },
  draft: { label: "Черновик", variant: "secondary" },
}

function fmtDate(iso: string): string {
  const d = new Date(iso)
  return d.toLocaleString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  })
}

function StatusBadge({ status }: { status: string }) {
  const s = STATUS[status] ?? { label: status, variant: "outline" as const }
  return <Badge variant={s.variant}>{s.label}</Badge>
}

export function OrdersPage() {
  const [orders, setOrders] = useState<AdminOrder[]>([])
  const [loading, setLoading] = useState(true)
  const [query, setQuery] = useState("")

  async function load() {
    setLoading(true)
    try {
      setOrders(await fetchOrders())
    } catch {
      toast.error("Не удалось загрузить историю заказов")
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    load()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const filtered = orders.filter((o) => {
    const q = query.toLowerCase()
    return (
      (o.user_name?.toLowerCase().includes(q) ?? false) ||
      (o.user_phone?.toLowerCase().includes(q) ?? false) ||
      (o.class?.toLowerCase().includes(q) ?? false) ||
      o.status.toLowerCase().includes(q) ||
      (o.order_ref?.toLowerCase().includes(q) ?? false)
    )
  })

  return (
    <Card className="border-none shadow-none">
      <CardHeader className="flex flex-row items-start justify-between gap-4 space-y-0">
        <div>
          <CardTitle className="flex items-center gap-2 text-xl">
            <History className="size-5" />
            История заказов
            <Badge variant="secondary" className="ml-1">
              {orders.length}
            </Badge>
          </CardTitle>
          <CardDescription>Все заказы такси, оформленные на платформе.</CardDescription>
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
      <div className="px-6 pb-6">
        <div className="overflow-hidden rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow className="bg-muted/50">
                <TableHead>Пользователь</TableHead>
                <TableHead>Маршрут</TableHead>
                <TableHead>Тариф</TableHead>
                <TableHead>Оплата</TableHead>
                <TableHead>Статус</TableHead>
                <TableHead>Дата</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {loading ? (
                Array.from({ length: 4 }).map((_, i) => (
                  <TableRow key={i}>
                    <TableCell colSpan={6}>
                      <Skeleton className="h-9 w-full" />
                    </TableCell>
                  </TableRow>
                ))
              ) : filtered.length === 0 ? (
                <TableRow>
                  <TableCell colSpan={6} className="h-24 text-center text-muted-foreground">
                    Заказов пока нет
                  </TableCell>
                </TableRow>
              ) : (
                filtered.map((o) => {
                  const from = o.route[0]?.fullname || o.route[0]?.short_text || "—"
                  const to =
                    o.route[o.route.length - 1]?.fullname ||
                    o.route[o.route.length - 1]?.short_text ||
                    "—"
                  return (
                    <TableRow key={o.id}>
                      <TableCell>
                        <div className="flex flex-col">
                          <span className="font-medium">{o.user_name || "—"}</span>
                          <span className="text-sm text-muted-foreground">
                            {o.user_phone || "—"}
                          </span>
                        </div>
                      </TableCell>
                      <TableCell>
                        <div className="flex items-center gap-1.5 text-sm">
                          <MapPin className="size-3.5 text-muted-foreground" />
                          <span>{from}</span>
                          <ArrowRight className="size-3.5 text-muted-foreground" />
                          <span>{to}</span>
                        </div>
                      </TableCell>
                      <TableCell className="capitalize">{o.class || "—"}</TableCell>
                      <TableCell className="capitalize">{o.payment_type || "—"}</TableCell>
                      <TableCell>
                        <StatusBadge status={o.status} />
                      </TableCell>
                      <TableCell className="text-sm text-muted-foreground">
                        {fmtDate(o.created_at)}
                      </TableCell>
                    </TableRow>
                  )
                })
              )}
            </TableBody>
          </Table>
        </div>
      </div>
    </Card>
  )
}
