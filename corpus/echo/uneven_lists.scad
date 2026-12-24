// Adding lists of different lengths keeps the shorter length.
echo([1,2,3]+[1,1], [1,2]-[1,1,1], [1,2]+[], [[1,2],[3]]+[[1,1]]);
// search() finds a list as a whole row and as the first column of a table.
t=[[[0,1],"a"],[[1,1],"b"],[[0,1],"c"]];
echo(search([[0,1]],t), search([[0,1]],t,num_returns_per_match=1), search([[0,1]],t,0));
echo(search([[0,1],[5,5]],t,1), search([[1,1]],t,1,0));
echo(search([[0,1]],[[0,1],[2,3]],1), search([[0,1]],[[[0,1]],[[1,1]]],1));
// A comprehension loop may start with nothing.
function down(n) = [for (; n > 0; n = n - 1) n];
echo(down(3));
