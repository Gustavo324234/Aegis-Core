use super::{find_item_index, new_short_id, now_iso, read_state, set_str_if_present, write_state};
use crate::enclave::TenantDB;
use serde_json::{json, Value};

// ── 3. Aegis Business & POS (`aegis.domain.business`) ─────────────────────────

fn business_default_state() -> Value {
    json!({ "products": [], "sales": [] })
}

fn business_build_overview(state: &Value) -> Value {
    let products = state
        .get("products")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let sales = state
        .get("sales")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut low_stock_count = 0usize;
    let mut inventory_value = 0.0f64;
    for p in &products {
        let stock = p.get("stock").and_then(Value::as_i64).unwrap_or(0);
        let min_stock = p.get("min_stock").and_then(Value::as_i64).unwrap_or(3);
        let price = p.get("price").and_then(Value::as_f64).unwrap_or(0.0);
        if stock <= min_stock {
            low_stock_count += 1;
        }
        if stock > 0 {
            inventory_value += (stock as f64) * price;
        }
    }

    let total_revenue: f64 = sales
        .iter()
        .filter_map(|s| s.get("total").and_then(Value::as_f64))
        .sum();

    json!({
        "success": true,
        "products": products,
        "sales": sales,
        "stats": {
            "total_products": products.len(),
            "low_stock_count": low_stock_count,
            "inventory_value": (inventory_value * 100.0).round() / 100.0,
            "total_sales_count": sales.len(),
            "total_revenue": (total_revenue * 100.0).round() / 100.0,
        }
    })
}

pub(super) fn execute_business_tool(
    db: &TenantDB,
    tool_name: &str,
    args: &Value,
) -> Result<Value, String> {
    let mut state = read_state(db, "aegis.domain.business", business_default_state())?;

    match tool_name {
        "biz_get_overview" => Ok(business_build_overview(&state)),
        "biz_add_product" => {
            let products = state["products"]
                .as_array_mut()
                .ok_or_else(|| "Corrupt business products state".to_string())?;
            let id_opt = args.get("id").and_then(Value::as_str);
            let barcode_opt = args.get("barcode").and_then(Value::as_str);
            let name_opt = args.get("name").and_then(Value::as_str);

            let existing_idx = find_item_index(products, id_opt, &["barcode"], barcode_opt)
                .or_else(|| find_item_index(products, id_opt, &["name"], name_opt));

            if let Some(idx) = existing_idx {
                if let Some(obj) = products[idx].as_object_mut() {
                    set_str_if_present(obj, args, "barcode");
                    set_str_if_present(obj, args, "name");
                    set_str_if_present(obj, args, "category");
                    if let Some(price) = args.get("price").and_then(Value::as_f64) {
                        obj.insert("price".into(), json!(price));
                    }
                    if let Some(cost) = args.get("cost").and_then(Value::as_f64) {
                        obj.insert("cost".into(), json!(cost));
                    }
                    if let Some(stock) = args.get("stock").and_then(Value::as_i64) {
                        obj.insert("stock".into(), json!(stock));
                    }
                    if let Some(min_stock) = args.get("min_stock").and_then(Value::as_i64) {
                        obj.insert("min_stock".into(), json!(min_stock));
                    }
                    obj.insert("updated_at".into(), json!(now_iso()));
                }
                let updated = products[idx].clone();
                write_state(db, "aegis.domain.business", &state)?;
                Ok(json!({ "success": true, "mode": "updated", "product": updated }))
            } else {
                let name = name_opt
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        "El campo 'name' es requerido para agregar un producto".to_string()
                    })?;
                let price = args.get("price").and_then(Value::as_f64).unwrap_or(0.0);
                let prod = json!({
                    "id": new_short_id("prd"),
                    "barcode": barcode_opt.unwrap_or("").trim(),
                    "name": name,
                    "category": args.get("category").and_then(Value::as_str).unwrap_or("General"),
                    "price": price,
                    "cost": args.get("cost").and_then(Value::as_f64).unwrap_or(0.0),
                    "stock": args.get("stock").and_then(Value::as_i64).unwrap_or(0),
                    "min_stock": args.get("min_stock").and_then(Value::as_i64).unwrap_or(3),
                    "updated_at": now_iso(),
                });
                products.insert(0, prod.clone());
                write_state(db, "aegis.domain.business", &state)?;
                Ok(json!({ "success": true, "mode": "created", "product": prod }))
            }
        }
        "biz_update_stock" => {
            let delta = args
                .get("quantity_change")
                .and_then(Value::as_i64)
                .ok_or_else(|| {
                    "Falta 'quantity_change' (entero positivo o negativo)".to_string()
                })?;
            let id_opt = args
                .get("product_id")
                .and_then(Value::as_str)
                .or_else(|| args.get("id").and_then(Value::as_str));
            let barcode_opt = args.get("barcode").and_then(Value::as_str);
            let name_opt = args.get("name").and_then(Value::as_str);

            let products = state["products"]
                .as_array_mut()
                .ok_or_else(|| "Corrupt business products state".to_string())?;

            let idx_opt = find_item_index(products, id_opt, &["barcode"], barcode_opt)
                .or_else(|| find_item_index(products, id_opt, &["name"], name_opt));

            let product = if let Some(idx) = idx_opt {
                let current = products[idx]
                    .get("stock")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let next_stock = (current + delta).max(0);
                if let Some(obj) = products[idx].as_object_mut() {
                    obj.insert("stock".into(), json!(next_stock));
                    obj.insert("updated_at".into(), json!(now_iso()));
                }
                products[idx].clone()
            } else if delta > 0 {
                let name = name_opt
                    .or(barcode_opt)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        "Producto no encontrado; indicá 'name' o 'barcode'".to_string()
                    })?;
                let prod = json!({
                    "id": new_short_id("prd"),
                    "barcode": barcode_opt.unwrap_or("").trim(),
                    "name": name,
                    "category": "General",
                    "price": args.get("price").and_then(Value::as_f64).unwrap_or(0.0),
                    "cost": 0.0,
                    "stock": delta,
                    "min_stock": 3,
                    "updated_at": now_iso(),
                });
                products.insert(0, prod.clone());
                prod
            } else {
                return Err("Producto no encontrado en el inventario".into());
            };

            let stock_val = product.get("stock").and_then(Value::as_i64).unwrap_or(0);
            let min_stock = product
                .get("min_stock")
                .and_then(Value::as_i64)
                .unwrap_or(3);
            write_state(db, "aegis.domain.business", &state)?;
            Ok(json!({
                "success": true,
                "product": product,
                "low_stock_alert": stock_val <= min_stock,
            }))
        }
        "biz_record_sale" => {
            let qty = args
                .get("quantity")
                .and_then(Value::as_i64)
                .unwrap_or(1)
                .max(1);
            let id_opt = args
                .get("product_id")
                .and_then(Value::as_str)
                .or_else(|| args.get("id").and_then(Value::as_str));
            let barcode_opt = args.get("barcode").and_then(Value::as_str);
            let name_opt = args
                .get("product_name")
                .and_then(Value::as_str)
                .or_else(|| args.get("name").and_then(Value::as_str));

            let (resolved_pid, resolved_name, unit_price, remaining_stock, low_stock_alert) = {
                let products = state["products"]
                    .as_array_mut()
                    .ok_or_else(|| "Corrupt business products state".to_string())?;
                let idx_opt = find_item_index(products, id_opt, &["barcode"], barcode_opt)
                    .or_else(|| find_item_index(products, id_opt, &["name"], name_opt));

                if let Some(idx) = idx_opt {
                    let catalog_price = products[idx]
                        .get("price")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let current = products[idx]
                        .get("stock")
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    let min_s = products[idx]
                        .get("min_stock")
                        .and_then(Value::as_i64)
                        .unwrap_or(3);
                    let next_stock = (current - qty).max(0);
                    let pid = products[idx]
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let pname = products[idx]
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Producto")
                        .to_string();
                    if let Some(obj) = products[idx].as_object_mut() {
                        obj.insert("stock".into(), json!(next_stock));
                        obj.insert("updated_at".into(), json!(now_iso()));
                    }
                    let effective_price = args
                        .get("unit_price")
                        .and_then(Value::as_f64)
                        .filter(|&p| p > 0.0)
                        .unwrap_or(catalog_price);
                    (
                        pid,
                        pname,
                        effective_price,
                        Some(next_stock),
                        next_stock <= min_s,
                    )
                } else {
                    let pname = name_opt
                        .or(barcode_opt)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            "Indicá qué producto se vendió ('product_name' o 'barcode')".to_string()
                        })?
                        .to_string();
                    let effective_price = args
                        .get("unit_price")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    (String::new(), pname, effective_price, None, false)
                }
            };

            let total = ((unit_price * (qty as f64)) * 100.0).round() / 100.0;
            let sale = json!({
                "id": new_short_id("sale"),
                "product_id": resolved_pid,
                "product_name": resolved_name,
                "quantity": qty,
                "unit_price": unit_price,
                "total": total,
                "customer": args.get("customer").and_then(Value::as_str).unwrap_or("Consumidor Final"),
                "payment_method": args.get("payment_method").and_then(Value::as_str).unwrap_or("efectivo"),
                "created_at": now_iso(),
            });

            if let Some(sales) = state.get_mut("sales").and_then(Value::as_array_mut) {
                sales.insert(0, sale.clone());
                if sales.len() > 500 {
                    sales.truncate(500);
                }
            }

            write_state(db, "aegis.domain.business", &state)?;
            Ok(json!({
                "success": true,
                "sale": sale,
                "remaining_stock": remaining_stock,
                "low_stock_alert": low_stock_alert,
            }))
        }
        "biz_delete_product" => {
            let products = state["products"]
                .as_array_mut()
                .ok_or_else(|| "Corrupt business products state".to_string())?;
            let idx = find_item_index(
                products,
                args.get("id").and_then(Value::as_str),
                &["barcode", "name"],
                args.get("barcode")
                    .and_then(Value::as_str)
                    .or_else(|| args.get("name").and_then(Value::as_str)),
            )
            .ok_or_else(|| "Producto no encontrado".to_string())?;
            let removed = products.remove(idx);
            write_state(db, "aegis.domain.business", &state)?;
            Ok(json!({ "success": true, "deleted": removed }))
        }
        _ => Err(format!(
            "Herramienta desconocida en Aegis Business & POS: {}",
            tool_name
        )),
    }
}
