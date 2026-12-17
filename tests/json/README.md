The `y_*.json` fixtures are from nst/JSONTestSuite's `test_parsing` directory:
https://github.com/nst/JSONTestSuite
Their MIT licence is in LICENSE.JSONTestSuite. They cover mixed arrays, duplicate
object keys, Unicode and exponent notation. numbers.json adds numeric boundaries
and empty containers. The integration test checks compact and pretty round trips.
