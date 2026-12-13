# Workflow C: chained SLAM clouds

A mobile or handheld (SLAM) survey of a large building often comes as several
partial clouds, each overlapping only its neighbours: ground floor, stair,
first floor, roof space. Cloud C does not touch the reference A, but it
overlaps B, which does. Register them as a chain, working outward from the
reference.

## Order matters

Cirrus registers the moving cloud onto the target **as the target is now**.
If the target has not been registered yet, the moving cloud lands relative to
its unregistered position, and Cirrus warns: "B is not aligned yet. C will
follow it, not the reference." A later move of B does not carry C along; the
Inspector then notes on C's registration "B moved after this alignment".

So always register a cloud before using it as a target:

1. Make A the reference.
2. Register B onto A.
3. Register C onto B (B now has a tick in the lists).
4. Register D onto C, and so on.

## Steps for each link

1. Select the next cloud in the chain and press **R**.
2. Set **Align** to that cloud and **To** to its registered neighbour. Leave
   **Reference** alone.
3. Untick **Keep vertical axis** if the SLAM clouds are not levelled.
4. Pick four or more pairs in the shared part. In a narrow overlap, such as a
   doorway or stair, pick on both sides of the opening and at different
   heights so the pairs do not lie on one line.
5. Apply, press **Shift R**, and in **Region** select the shared part on the
   target (the lasso works on the target while Fine align is open). A tight
   region keeps the refinement on the true overlap.
6. Run, review, apply.

Leave **Estimate scale** off unless the SLAM system is known to drift in
scale; check the implied scale in the pairs window to decide.

## Limiting drift

Errors add up along a chain. To keep them small:

- keep each overlap generous, with surfaces in several directions;
- check each link's score and residual map before moving on;
- where the far end of the chain overlaps the reference again (a loop around a
  courtyard, for example), check the residuals there with a pairs session
  onto the reference, without applying it: the pair RMSE shows the drift
  accumulated along the chain.
