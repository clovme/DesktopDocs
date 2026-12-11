## Default Permission

原生截图插件的默认权限：发起或取消截图。
宿主主窗口通常只需要 allow-start；原生覆盖层不经过 WebView 权限模型。

#### This default permission set includes the following:

- `allow-start`
- `allow-cancel`

## Permission Table

<table>
<tr>
<th>Identifier</th>
<th>Description</th>
</tr>


<tr>
<td>

`shot:allow-cancel`

</td>
<td>

Enables the cancel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:deny-cancel`

</td>
<td>

Denies the cancel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:allow-start`

</td>
<td>

Enables the start command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:deny-start`

</td>
<td>

Denies the start command without any pre-configured scope.

</td>
</tr>
</table>
