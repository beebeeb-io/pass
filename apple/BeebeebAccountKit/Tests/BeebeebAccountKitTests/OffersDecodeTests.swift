import XCTest
@testable import BeebeebAccountKit

final class OffersDecodeTests: XCTestCase {
    func testDecodesSampleOffers() throws {
        let json = """
        {"v":1,"source":"server","default_plan":"basic","plans":[
          {"id":"basic","name":"Basic","storage_bytes":214748364800,"storage_amount":"200","storage_unit":"GB",
           "sort_order":2,"features":["E2E"],"available":true,"savings_percent":22,
           "periods":[
             {"period":"monthly","product_id":"io.beebeeb.pass.basic.monthly","price":"4.99","currency":"EUR",
              "display_price":"€ 4,99","per_month":"4.99","trial_days":14},
             {"period":"yearly","product_id":"io.beebeeb.pass.basic.yearly","price":null,"currency":null,
              "display_price":null,"per_month":null,"trial_days":null}]}]}
        """
        let o = try JSONDecoder().decode(Offers.self, from: Data(json.utf8))
        XCTAssertEqual(o.defaultPlan, "basic")
        XCTAssertEqual(o.plans[0].storageBytes, 214_748_364_800)
        XCTAssertEqual(o.plans[0].savingsPercent, 22)
        XCTAssertEqual(o.plans[0].periods[0].trialDays, 14)
        XCTAssertNil(o.plans[0].periods[1].price)
    }
}
