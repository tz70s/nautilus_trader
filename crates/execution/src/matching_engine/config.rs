// -------------------------------------------------------------------------------------------------
//  Copyright (C) 2015-2026 Nautech Systems Pty Ltd. All rights reserved.
//  https://nautechsystems.io
//
//  Licensed under the GNU Lesser General Public License Version 3.0 (the "License");
//  You may not use this file except in compliance with the License.
//  You may obtain a copy of the License at https://www.gnu.org/licenses/lgpl-3.0.en.html
//
//  Unless required by applicable law or agreed to in writing, software
//  distributed under the License is distributed on an "AS IS" BASIS,
//  WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
//  See the License for the specific language governing permissions and
//  limitations under the License.
// -------------------------------------------------------------------------------------------------

use std::{cell::RefCell, fmt, rc::Rc};

use ahash::AHashMap;
use nautilus_model::{data::order::OrderId, identifiers::InstrumentId};
use serde::{Deserialize, Serialize};

/// Queue priority by rate, as Hyperliquid's: among orders less than
/// `queue_priority_ms` old, a higher rate goes ahead, and an equal one keeps
/// arrival order.
///
/// A book delta can't carry an order's rate or the order it went ahead of,
/// so the replay that streams the deltas fills these tables beside them, by
/// book order id, and the matching engine drops an order's entries once it
/// leaves the book. `rates` holds each order's rate where it is known.
/// `orders` holds each order that the venue placed ahead of an earlier order
/// at its price (its `insert_before`): the order it went ahead of. An order
/// without a known rate is taken to pay `inserted_rate` if it is in
/// `orders`, else none. Own orders pay their instrument's rate in
/// `own_rates`, else `own_rate`, but none once modified.
#[derive(Clone, Default)]
pub struct InsertBefore {
    pub orders: Rc<RefCell<AHashMap<OrderId, OrderId>>>,
    pub rates: Rc<RefCell<AHashMap<OrderId, u64>>>,
    pub own_rate: u64,
    pub own_rates: AHashMap<InstrumentId, u64>,
    pub inserted_rate: u64,
}

impl InsertBefore {
    /// The rate our own new orders on `instrument_id` pay.
    #[must_use]
    pub fn own_rate_of(&self, instrument_id: &InstrumentId) -> u64 {
        self.own_rates
            .get(instrument_id)
            .copied()
            .unwrap_or(self.own_rate)
    }

    #[must_use]
    pub fn rate(&self, id: &OrderId) -> u64 {
        if let Some(&rate) = self.rates.borrow().get(id) {
            rate
        } else if self.orders.borrow().contains_key(id) {
            self.inserted_rate
        } else {
            0
        }
    }

    /// Forgets an order that left the book.
    pub fn remove(&self, id: &OrderId) {
        self.orders.borrow_mut().remove(id);
        self.rates.borrow_mut().remove(id);
    }
}

impl fmt::Debug for InsertBefore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "InsertBefore({} orders, {} rates, own rate {}, own rates {:?}, inserted rate {})",
            self.orders.borrow().len(),
            self.rates.borrow().len(),
            self.own_rate,
            self.own_rates,
            self.inserted_rate
        )
    }
}

/// Configuration for `OrderMatchingEngine` instances.
///
/// With `defer_option_settlement`, automatic checks at the exact option expiry
/// timestamp cancel orders but defer settlement to `process_instrument_expiration`.
/// To settle at expiry, the caller schedules that call after processing the
/// timestamp's market data. Automatic checks after expiry can also settle.
/// Explicit contract-close events bypass this deferral.
#[derive(Debug, Clone, Deserialize, Serialize, bon::Builder)]
#[serde(default, deny_unknown_fields)]
pub struct OrderMatchingEngineConfig {
    #[builder(default = true)]
    pub bar_execution: bool,
    #[builder(default)]
    pub bar_adaptive_high_low_ordering: bool,
    #[builder(default = true)]
    pub trade_execution: bool,
    #[builder(default)]
    pub liquidity_consumption: bool,
    #[builder(default = true)]
    pub reject_stop_orders: bool,
    #[builder(default = true)]
    pub support_gtd_orders: bool,
    #[builder(default = true)]
    pub support_contingent_orders: bool,
    #[builder(default = true)]
    pub use_position_ids: bool,
    #[builder(default)]
    pub use_random_ids: bool,
    #[builder(default = true)]
    pub use_reduce_only: bool,
    #[builder(default)]
    pub use_market_order_acks: bool,
    #[builder(default)]
    pub queue_position: bool,
    /// If a resting maker order fills when the book reaches its price, not
    /// only when a trade does. Book data can't tell a taker reaching the
    /// price from a post-only order that the resting one would have
    /// rejected, so with this off only trades fill resting orders.
    #[builder(default = true)]
    pub book_execution: bool,
    /// If set, a new resting order goes ahead of the orders at its price
    /// that arrived within this many milliseconds before it, as one paying a
    /// venue's queue priority fee does (Hyperliquid's: 400 ms), and stays
    /// behind older ones. On an L3 book; on others it joins the front. Any
    /// modified order joins the back, since the venue makes it a new order.
    pub queue_priority_ms: Option<u64>,
    /// A trade whose id starts with this only fills resting orders that are
    /// at the front of their price's queue (or priced through the trade): it
    /// doesn't advance any order's queue position. A backtest replaying its
    /// own past fills uses it, so the takers that traded with it meet the
    /// simulated orders without taking other participants' book orders.
    pub fill_only_trade_prefix: Option<String>,
    /// With `queue_priority_ms` on an L3 book, the priority rates: an order
    /// goes ahead of the orders at its price less than `queue_priority_ms`
    /// old at a lower rate, and stays behind those at an equal or higher one;
    /// a book order that went ahead of an order ahead of an own order is
    /// ahead of it too.
    #[serde(skip)]
    pub insert_before: Option<InsertBefore>,
    #[builder(default)]
    pub oto_full_trigger: bool,
    #[builder(default)]
    pub defer_option_settlement: bool,
    pub price_protection_points: Option<u32>,
}

impl Default for OrderMatchingEngineConfig {
    fn default() -> Self {
        Self::builder().build()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    fn test_default() {
        let config = OrderMatchingEngineConfig::default();
        assert!(config.bar_execution);
        assert!(!config.bar_adaptive_high_low_ordering);
        assert!(config.trade_execution);
        assert!(!config.liquidity_consumption);
        assert!(config.reject_stop_orders);
        assert!(config.support_gtd_orders);
        assert!(config.support_contingent_orders);
        assert!(config.use_position_ids);
        assert!(!config.use_random_ids);
        assert!(config.use_reduce_only);
        assert!(!config.use_market_order_acks);
        assert!(!config.queue_position);
        assert!(config.book_execution);
        assert_eq!(config.queue_priority_ms, None);
        assert!(!config.oto_full_trigger);
        assert!(!config.defer_option_settlement);
        assert_eq!(config.price_protection_points, None);
    }

    #[rstest]
    fn test_own_rate_of_falls_back_to_own_rate() {
        let btc = InstrumentId::from("BTC-USD-PERP.HYPERLIQUID");
        let eth = InstrumentId::from("ETH-USD-PERP.HYPERLIQUID");
        let inserts = InsertBefore {
            own_rate: 10,
            own_rates: AHashMap::from_iter([(btc, 30)]),
            ..Default::default()
        };
        assert_eq!(inserts.own_rate_of(&btc), 30);
        assert_eq!(inserts.own_rate_of(&eth), 10);
    }
}
