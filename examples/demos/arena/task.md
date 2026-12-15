# Task

A van has to visit every city on a map and drive back to where it started. Write the route planner.

Write one complete tato file with:

- `fn tour(cities: List<City>) -> List<Int>`: the order to visit the cities in, as indexes into `cities`. Every index from 0 to n-1 appears exactly once. The van returns to the first city at the end, so do not repeat it. No cities means an empty list.

You are one of 8 competing on the same hidden map of 40 cities. Every route is checked, and the shortest valid one wins, so always driving to the nearest city next is unlikely to be enough.

Limits: the whole run gets 10 seconds in a tree-walking interpreter. Recursion deeper than 10000 calls fails. Reading a variable that holds a list copies the list. `tour` and everything it calls must have no effects. Names starting with `arena_` are taken. You may add helper functions; do not add `main` or tests.

Reply with the file in a single code block.

This code is already in the program. Use it, but do not repeat it:

